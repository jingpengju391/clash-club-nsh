//! Only Smart is bundled. A channel never resolves to a stale build-time
//! sidecar or to an arbitrary path taken from a profile or backup.
use super::Catalog;
use crate::storage::child;
use anyhow::{Result, bail, ensure};
use serde_json::json;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Core {
    Smart,
    Stable,
    Alpha,
    Custom,
}

impl Core {
    pub const ALL: [Self; 4] = [Self::Smart, Self::Stable, Self::Alpha, Self::Custom];

    pub fn from_id(id: &str) -> Result<Self> {
        Self::ALL
            .into_iter()
            .find(|core| core.id() == id)
            .ok_or_else(|| anyhow::anyhow!("不支持的内核类型"))
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Smart => "mihomo-smart",
            Self::Stable => "mihomo",
            Self::Alpha => "mihomo-alpha",
            Self::Custom => "mihomo-specific",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Smart => "Smart",
            Self::Stable => "稳定版",
            Self::Alpha => "Alpha",
            Self::Custom => "指定版本",
        }
    }

    pub fn optional(self) -> bool {
        matches!(self, Self::Stable | Self::Alpha)
    }

    pub(crate) fn local_file(self, root: &Path) -> Result<PathBuf> {
        ensure!(self != Self::Smart, "内置 Smart 随应用更新");
        child(
            root,
            &format!("cores/{}{}", self.id(), std::env::consts::EXE_SUFFIX),
        )
    }

    pub fn binary(self, root: &Path, assets: &Path) -> Result<PathBuf> {
        let path = if self == Self::Smart {
            assets
                .join("sidecar")
                .join(format!("{}{}", self.id(), std::env::consts::EXE_SUFFIX))
        } else {
            self.local_file(root)?
        };
        if !executable(&path) {
            match self {
                Self::Smart => bail!("未找到可执行的内置 Smart，请先准备内核资源或重新安装应用"),
                Self::Custom => bail!("请先把可执行的指定版本放到数据目录的 cores 文件夹"),
                _ => bail!(
                    "{}未安装或不可执行，请到「内核设置」下载或导入",
                    self.label()
                ),
            }
        }
        Ok(path)
    }
}

fn executable(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    if !meta.is_file() || meta.len() == 0 {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return false;
        }
    }
    true
}

impl Catalog {
    // Resolve on the destination machine, never in the temporary directory
    // used to read a backup. An explicit custom core is not an old bundled one.
    pub(crate) fn fallback_core(&mut self, root: &Path) -> Result<Option<Core>> {
        let selected = Core::from_id(self.core())?;
        if selected.optional() && !executable(&selected.local_file(root)?) {
            self.app["core"] = json!(Core::Smart.id());
            // Switching the executable alone must not rewrite existing groups or routes.
            self.app["enableSmartOverride"] = json!(false);
            return Ok(Some(selected));
        }
        Ok(None)
    }
}
