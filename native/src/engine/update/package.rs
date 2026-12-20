//! scripts/native.mjs ships a standalone directory, not an NSH CLI bundle.
//! Only replace a known application tree. On macOS the system installer owns
//! the bundle and its privileged core. Only other platforms swap directories.
use anyhow::{Context, Result, ensure};
use nsh_updater::install::Installation;
#[cfg(not(target_os = "macos"))]
use nsh_updater::install::Staged;
use std::{
    env, fs,
    path::{Path, PathBuf},
};

const MANUAL: &str = "安装目录中有额外文件，请从发布页手动更新";
const EXE: &str = if cfg!(windows) {
    "clash-club.exe"
} else {
    "clash-club"
};
use crate::config::core::BINARY;

const TSNET: &str = if cfg!(windows) {
    "concord_tsnet.dll"
} else if cfg!(target_os = "macos") {
    "libconcord_tsnet.dylib"
} else {
    "libconcord_tsnet.so"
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
    let suffix = if mac { "Clash Club.app" } else { "Clash Club" };
    let root = exe
        .ancestors()
        .nth(if mac { 3 } else { 1 })
        .context(LAYOUT)?;
    let bin = if mac {
        root.join("Contents/MacOS")
    } else {
        root.to_owned()
    };
    let known_layout =
        root.ends_with(suffix) || (cfg!(windows) && root.ends_with("Clash Club/app"));
    ensure!(
        known_layout && bin.join(EXE) == exe && exe.is_file(),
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
            &["MacOS", "Resources", "_CodeSignature", "Library"],
        )?;
        entries(&bin, &[EXE, "club-network"], &[])?;
        let library = contents.join("Library");
        if library.is_dir() {
            entries(&library, &[], &["LaunchDaemons"])?;
            entries(
                &library.join("LaunchDaemons"),
                &["org.clash.club.network.plist"],
                &[],
            )?;
        }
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
        &["LICENSE", "AppIcon.icns", "service-icons-LICENSE.md"],
        &["files", "sidecar"],
    )?;
    entries(
        &resources.join("sidecar"),
        &[BINARY, TSNET, "LICENSE", "THIRD_PARTY_NOTICES.md"],
        &[],
    )?;
    // Older installations may still contain Model.bin and geoip.dat.
    entries(
        &resources.join("files"),
        &[
            "country.mmdb",
            "geoip.metadb",
            "geosite.dat",
            "geoip.dat",
            "ASN.mmdb",
            "Model.bin",
        ],
        &[],
    )?;
    ensure!(resources.join("sidecar").join(BINARY).is_file(), LAYOUT);
    Installation::directory(root, exe).context(LAYOUT)
}

pub(super) fn current(data: &Path) -> Result<(PathBuf, Installation)> {
    let exe = env::current_exe()?.canonicalize()?;
    let package = installation(&exe, data)?;
    #[cfg(target_os = "macos")]
    ensure!(
        exe == Path::new("/Applications/Clash Club.app/Contents/MacOS/clash-club"),
        "请通过 PKG 将应用安装到「应用程序」后再更新"
    );
    #[cfg(not(target_os = "macos"))]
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

#[cfg(target_os = "macos")]
pub(super) struct Staged {
    path: tempfile::TempPath,
    metadata: fs::Metadata,
}

#[cfg(target_os = "macos")]
impl Staged {
    pub(super) fn prepare(path: tempfile::TempPath) -> Result<Self> {
        let metadata = path.symlink_metadata()?;
        ensure!(
            metadata.is_file()
                && std::process::Command::new("/usr/sbin/spctl")
                    .args(["--assess", "--type", "install"])
                    .arg(&path)
                    .status()?
                    .success(),
            "macOS 未通过安装包安全检查，请从发布页核对来源和签名"
        );
        Ok(Self { path, metadata })
    }

    fn validate(&self) -> Result<()> {
        use std::os::unix::fs::MetadataExt;
        let now = self.path.symlink_metadata()?;
        ensure!(
            now.is_file()
                && now.dev() == self.metadata.dev()
                && now.ino() == self.metadata.ino()
                && now.len() == self.metadata.len()
                && now.modified()? == self.metadata.modified()?,
            "安装包已更改，请重新下载"
        );
        Ok(())
    }

    pub(super) fn open(self) -> Result<()> {
        ensure!(
            std::process::Command::new("/usr/bin/open")
                .args(["-a", "/System/Library/CoreServices/Installer.app"])
                .arg(&self.path)
                .status()?
                .success(),
            "无法打开 macOS 安装器"
        );
        // Installer reads the file after this process exits. Leave it in the OS temp directory.
        self.path.keep()?;
        Ok(())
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
        #[cfg(target_os = "macos")]
        self.staged.validate()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(dir: &Path) -> Result<PathBuf> {
        let (bin, resources) = if cfg!(target_os = "macos") {
            let contents = dir.join("Clash Club.app/Contents");
            fs::create_dir_all(contents.join("_CodeSignature"))?;
            (contents.join("MacOS"), contents.join("Resources"))
        } else {
            let root = dir.join(if cfg!(windows) {
                "Clash Club/app"
            } else {
                "Clash Club"
            });
            (root.clone(), root.join("resources"))
        };
        fs::create_dir_all(&bin)?;
        fs::create_dir_all(resources.join("sidecar"))?;
        fs::create_dir_all(resources.join("files"))?;
        fs::write(resources.join("sidecar").join(BINARY), b"core")?;
        fs::write(resources.join("service-icons-LICENSE.md"), b"license")?;
        let exe = bin.join(EXE);
        fs::write(&exe, b"original")?;
        Ok(exe)
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn reject_changed_installer_before_stopping_the_core() -> Result<()> {
        let path = tempfile::Builder::new()
            .suffix(".pkg")
            .tempfile()?
            .into_temp_path();
        let staged = Staged {
            metadata: path.symlink_metadata()?,
            path,
        };
        staged.validate()?;
        fs::write(&staged.path, b"changed")?;
        assert!(staged.validate().is_err());
        Ok(())
    }

    #[test]
    fn accept_bundled_components_but_reject_extra_files() -> Result<()> {
        let tmp = tempfile::tempdir()?;
        let exe = fixture(tmp.path())?;
        let data = tmp.path().join("data");
        let bin = exe.parent().unwrap();
        let sidecar = if cfg!(target_os = "macos") {
            let contents = bin.parent().unwrap();
            let daemons = contents.join("Library/LaunchDaemons");
            fs::create_dir_all(&daemons)?;
            fs::write(daemons.join("org.clash.club.network.plist"), b"plist")?;
            fs::write(bin.join("club-network"), b"helper")?;
            contents.join("Resources/sidecar")
        } else {
            bin.join("resources/sidecar")
        };
        for name in [TSNET, "LICENSE", "THIRD_PARTY_NOTICES.md"] {
            fs::write(sidecar.join(name), b"fixture")?;
        }
        installation(&exe, &data)?;
        fs::write(sidecar.join("notes.txt"), b"keep")?;
        assert!(installation(&exe, &data).is_err());
        Ok(())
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
