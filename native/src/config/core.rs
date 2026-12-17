//! Only built-in Concord is bundled. A channel never resolves to a stale
//! build-time sidecar or to an arbitrary path taken from a profile or backup.
use super::Catalog;
use anyhow::{Result, bail};
use serde_json::json;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Core {
    Smart,
}

impl Core {
    pub const ALL: [Self; 1] = [Self::Smart];

    pub fn from_id(id: &str) -> Result<Self> {
        match id {
            "concord" | "mihomo-smart" | "mihomo" | "mihomo-alpha" | "mihomo-specific" => {
                Ok(Self::Smart)
            }
            _ => bail!("不支持的内核类型"),
        }
    }

    pub fn id(self) -> &'static str {
        "concord"
    }

    pub fn label(self) -> &'static str {
        "Concord"
    }

    pub fn is_concord(self) -> bool {
        true
    }

    pub fn binary(self, _root: &Path, assets: &Path) -> Result<PathBuf> {
        let path =
            assets
                .join("sidecar")
                .join(format!("{}{}", self.id(), std::env::consts::EXE_SUFFIX));
        if !executable(&path) {
            bail!("未找到可执行的内置 Concord，请先准备内核资源或重新安装应用");
        }
        Ok(path)
    }
}

fn executable(path: &Path) -> bool {
    let Ok(meta) = path.metadata() else {
        return false;
    };
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o111 == 0 {
            return false;
        }
    }
    meta.is_file() && meta.len() != 0
}

impl Catalog {
    pub(crate) fn fallback_core(&mut self, _root: &Path) -> Result<Option<Core>> {
        if self.app["core"] != Core::Smart.id() {
            self.app["core"] = json!(Core::Smart.id());
        }
        Ok(None)
    }
}
