//! scripts/native.mjs ships a standalone directory, not an NSH CLI bundle.
//! Only replace a known application tree. The updater swaps the whole tree,
//! including any portable data or user files a user might have put there.
use anyhow::{Context, Result, ensure};
use nsh_updater::install::{Installation, Staged};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

const MANUAL: &str = "安装目录中有额外文件，请从发布页手动更新";
const EXE: &str = if cfg!(windows) {
    "clash-party-native.exe"
} else {
    "clash-party-native"
};
const SMART: &str = if cfg!(windows) {
    "mihomo-smart.exe"
} else {
    "mihomo-smart"
};

fn entries(dir: &Path, files: &[&str], dirs: &[&str]) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        let name = entry.file_name();
        let name = name.to_str().context(MANUAL)?;
        // A running Windows .exe can be renamed but cannot be deleted until exit.
        let previous = cfg!(windows)
            && files.contains(&EXE)
            && name
                .strip_prefix(".nsh-updater-old-")
                .and_then(|n| n.split_once('-'))
                .is_some_and(|(pid, file)| pid.parse::<u32>().is_ok() && file == EXE);
        ensure!(
            (kind.is_file()
                && (files.contains(&name)
                    || previous
                    || (cfg!(target_os = "macos") && name == ".DS_Store")))
                || (kind.is_dir() && dirs.contains(&name)),
            MANUAL
        );
    }
    Ok(())
}

fn installation(exe: &Path, data: &Path) -> Result<Installation> {
    const LAYOUT: &str = "仅支持在原版安装目录内更新，请从发布页手动下载";
    let mac = cfg!(target_os = "macos");
    let suffix = if mac {
        "Clash Party Native.app"
    } else {
        "Clash Party Native"
    };
    let root = exe
        .ancestors()
        .nth(if mac { 3 } else { 1 })
        .context(LAYOUT)?;
    let bin = if mac {
        root.join("Contents/MacOS")
    } else {
        root.to_owned()
    };
    ensure!(
        root.ends_with(suffix) && bin.join(EXE) == exe && exe.is_file(),
        LAYOUT
    );
    ensure!(
        !data.starts_with(root)
            && !bin.join("PORTABLE").exists()
            && !bin.join("data-native").exists(),
        "便携版或数据目录位于安装包内，请保留数据并手动更新"
    );
    let resources = if mac {
        entries(root, &[], &["Contents"])?;
        let contents = root.join("Contents");
        entries(
            &contents,
            &["Info.plist"],
            &["MacOS", "Resources", "_CodeSignature"],
        )?;
        entries(&bin, &[EXE], &[])?;
        entries(&contents.join("_CodeSignature"), &["CodeResources"], &[])?;
        contents.join("Resources")
    } else {
        entries(
            root,
            &[
                EXE,
                if cfg!(windows) {
                    "icon.ico"
                } else {
                    "icon.png"
                },
            ],
            &["resources"],
        )?;
        root.join("resources")
    };
    entries(
        &resources,
        &["LICENSE", "AppIcon.icns"],
        &["files", "sidecar"],
    )?;
    let sidecars: &[&str] = if mac { &[SMART, "smart-tun"] } else { &[SMART] };
    entries(&resources.join("sidecar"), sidecars, &[])?;
    entries(
        &resources.join("files"),
        &[
            "country.mmdb",
            "geoip.metadb",
            "geosite.dat",
            "geoip.dat",
            "ASN.mmdb",
            "Model.bin",
            "ClashPartyHelper.pkg",
        ],
        &[],
    )?;
    ensure!(resources.join("sidecar").join(SMART).is_file(), LAYOUT);
    Installation::directory(root, exe).context(LAYOUT)
}

pub(super) fn current(data: &Path) -> Result<(PathBuf, Installation)> {
    let exe = env::current_exe()?.canonicalize()?;
    let package = installation(&exe, data)?;
    ensure!(package.can_install(), "安装目录不可写，请从发布页手动更新");
    Ok((exe, package))
}

#[cfg(windows)]
pub(super) fn cleanup(data: &Path) {
    if let Ok(exe) = env::current_exe().and_then(|path| path.canonicalize())
        && let Ok(package) = installation(&exe, data)
    {
        package.remove_leftovers();
    }
}

pub(super) struct Ready {
    pub tag: String,
    pub exe: PathBuf,
    pub staged: Staged,
}

impl Ready {
    pub fn validate(&self, data: &Path) -> Result<()> {
        ensure!(
            current(data)?.0 == self.exe,
            "安装位置已改变，请重新检查更新"
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(dir: &Path) -> Result<PathBuf> {
        let (bin, resources) = if cfg!(target_os = "macos") {
            let contents = dir.join("Clash Party Native.app/Contents");
            fs::create_dir_all(contents.join("_CodeSignature"))?;
            (contents.join("MacOS"), contents.join("Resources"))
        } else {
            let root = dir.join("Clash Party Native");
            (root.clone(), root.join("resources"))
        };
        fs::create_dir_all(&bin)?;
        fs::create_dir_all(resources.join("sidecar"))?;
        fs::create_dir_all(resources.join("files"))?;
        fs::write(resources.join("sidecar").join(SMART), b"core")?;
        #[cfg(target_os = "macos")]
        fs::write(resources.join("sidecar/smart-tun"), b"gate")?;
        let exe = bin.join(EXE);
        fs::write(&exe, b"original")?;
        Ok(exe)
    }

    #[test]
    fn reject_portable_data_and_unmanaged_files_before_replacement() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let exe = fixture(tmp.path())?;
        let data = tmp.path().join("data");
        let bin = exe.parent().unwrap();
        let app = installation(&exe, &data)?;
        assert!(app.can_install());
        assert!(installation(&exe, &bin.join("custom-data")).is_err());
        assert!(installation(&tmp.path().join(EXE), &data).is_err());
        for name in ["PORTABLE", "data-native", "notes.txt"] {
            let other = bin.join(name);
            fs::write(&other, b"keep")?;
            assert!(installation(&exe, &data).is_err());
            assert_eq!(fs::read(&other)?, b"keep");
            fs::remove_file(other)?;
        }
        let invalid = tmp.path().join("bad.zip");
        fs::write(&invalid, b"invalid archive")?;
        assert!(app.stage(&invalid).is_err());
        assert_eq!(fs::read(exe)?, b"original");
        Ok(())
    }
}
