//! User-triggered installations only. Download and unpack off the service
//! loop. Only the service may publish a verified candidate into cores/.
use crate::{
    config::{core::Core, subscription::read_body},
    storage::{child, private_dir},
};
use anyhow::{Context, Result, bail, ensure};
use futures_util::StreamExt;
use ring::digest;
use serde::Deserialize;
use std::{
    fs::File,
    io::{self, BufReader, BufWriter, Read, Seek, Write},
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tempfile::TempPath;
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

const MAX_ARCHIVE: u64 = 64 * 1024 * 1024;
const MAX_BINARY: u64 = 128 * 1024 * 1024;
const ALPHA_TAG: &str = "Prerelease-Alpha";

pub(super) struct Candidate {
    path: TempPath,
    pub version: String,
}

impl Candidate {
    pub fn install(self, root: &Path, channel: Core) -> Result<String> {
        let target = channel.local_file(root)?;
        self.path
            .persist(target)
            .context("无法替换内核，请检查文件权限和占用情况")?;
        Ok(self.version)
    }
}

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    digest: Option<String>,
    size: u64,
}

fn version_matches(channel: Core, version: &str) -> bool {
    match channel {
        Core::Stable => version.strip_prefix('v').is_some_and(|s| {
            s.split('.').count() == 3
                && s.split('.')
                    .all(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        }),
        Core::Alpha => version.strip_prefix("alpha-").is_some_and(|s| {
            (7..=40).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
        }),
        _ => false,
    }
}

fn platform(os: &str, arch: &str) -> Result<(&'static str, &'static str, &'static str)> {
    let os = match os {
        "macos" => "darwin",
        "linux" => "linux",
        "windows" => "windows",
        _ => bail!("不支持当前系统"),
    };
    let arch = match arch {
        "aarch64" => "arm64",
        "x86_64" => "amd64",
        "x86" if os != "darwin" => "386",
        _ => bail!("不支持当前处理器架构"),
    };
    Ok((os, arch, if os == "windows" { "zip" } else { "gz" }))
}

impl Release {
    fn select(&self, channel: Core, os: &str, arch: &str) -> Result<(&Asset, &str)> {
        let (os, arch, ext) = platform(os, arch)?;
        let arch = if arch == "amd64" {
            "amd64-compatible"
        } else {
            arch
        };
        let prefix = format!("mihomo-{os}-{arch}-");
        let suffix = format!(".{ext}");
        let mut candidates = self.assets.iter().filter_map(|asset| {
            let ver = asset.name.strip_prefix(&prefix)?.strip_suffix(&suffix)?;
            let tag = if channel == Core::Alpha {
                ALPHA_TAG
            } else {
                ver
            };
            (version_matches(channel, ver) && self.tag_name == tag).then_some((asset, ver))
        });
        let (asset, ver) = candidates
            .next()
            .context("官方发布页没有适配当前系统的内核，请手动导入")?;
        ensure!(
            candidates.next().is_none(),
            "找到了多个内核文件，请手动导入"
        );
        ensure!((1..=MAX_ARCHIVE).contains(&asset.size), "下载包大小异常");
        Ok((asset, ver))
    }
}

async fn receive(response: reqwest::Response, asset: &Asset, mut file: File) -> Result<File> {
    let expected = asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
        .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
        .context("官方未提供可用的 SHA-256，请验证来源后手动导入")?;
    ensure!(
        response.status().is_success(),
        "内核下载失败，HTTP {}",
        response.status()
    );
    let mut stream = response.bytes_stream();
    let mut hash = digest::Context::new(&digest::SHA256);
    let mut size = 0;
    {
        let mut out = BufWriter::with_capacity(128 * 1024, &mut file);
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| e.without_url())?;
            size += chunk.len() as u64;
            ensure!(size <= asset.size && size <= MAX_ARCHIVE, "内核下载包过大");
            hash.update(&chunk);
            out.write_all(&chunk)?;
        }
        out.flush()?;
    }
    ensure!(size == asset.size, "内核下载不完整，请重试");
    let actual = hash
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    ensure!(
        actual.eq_ignore_ascii_case(expected),
        "内核 SHA-256 不匹配，已取消安装"
    );
    file.rewind()?;
    Ok(file)
}

async fn download(channel: Core, dir: &Path) -> Result<(File, String)> {
    let client = reqwest::Client::builder()
        .user_agent(concat!("Clash-Party-Native/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .no_gzip()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(180))
        .build()?;
    let endpoint = match channel {
        Core::Stable => "latest",
        Core::Alpha => "tags/Prerelease-Alpha",
        _ => bail!("此内核不支持下载"),
    };
    let response = client
        .get(format!(
            "https://api.github.com/repos/MetaCubeX/mihomo/releases/{endpoint}"
        ))
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .context("读取官方发布信息失败，请检查网络或手动导入")?;
    let data = read_body(response, 2 * 1024 * 1024)
        .await
        .context("读取官方发布信息失败")?;
    let release: Release = serde_json::from_slice(&data).context("无法读取内核发布信息")?;
    let (asset, version) = release.select(channel, std::env::consts::OS, std::env::consts::ARCH)?;
    // Build the URL from the validated version and platform. Never accept a
    // download host from a settings file, subscription or release description.
    let url = format!(
        "https://github.com/MetaCubeX/mihomo/releases/download/{}/{}",
        release.tag_name, asset.name
    );
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("内核下载失败，请检查网络或手动导入")?;
    let file = receive(response, asset, tempfile::tempfile_in(dir)?).await?;
    Ok((file, version.to_owned()))
}

fn unpack(file: File, dir: &Path) -> Result<TempPath> {
    let meta = file.metadata()?;
    ensure!(
        meta.is_file() && (1..=MAX_BINARY).contains(&meta.len()),
        "请选择有效的内核文件"
    );
    let mut input = BufReader::new(file);
    let mut magic = [0; 4];
    input.read_exact(&mut magic).context("内核文件不完整")?;
    input.rewind()?;
    let mut candidate = tempfile::Builder::new()
        .prefix(".install-")
        .suffix(std::env::consts::EXE_SUFFIX)
        .tempfile_in(dir)?;
    let mut copy = |source: &mut dyn Read| -> Result<()> {
        let mut out = BufWriter::with_capacity(128 * 1024, candidate.as_file_mut());
        let n = io::copy(&mut source.take(MAX_BINARY + 1), &mut out)?;
        ensure!((1..=MAX_BINARY).contains(&n), "解压后的内核为空或过大");
        out.flush()?;
        Ok(())
    };
    if magic.starts_with(&[0x1f, 0x8b]) {
        copy(&mut flate2::read::MultiGzDecoder::new(input)).context("无法解压内核 GZip 文件")?;
    } else if magic == *b"PK\x03\x04" {
        let mut zip = zip::ZipArchive::new(input).context("无法读取内核 ZIP")?;
        ensure!(zip.len() <= 32, "ZIP 文件过多，请选择单独的内核压缩包");
        let mut found = false;
        for i in 0..zip.len() {
            let mut entry = zip.by_index(i)?;
            if !entry.is_file() || !entry.name().to_ascii_lowercase().ends_with(".exe") {
                continue;
            }
            ensure!(
                !found && !entry.is_symlink() && entry.enclosed_name().is_some(),
                "请选择只含一个内核程序的 ZIP"
            );
            // Stream only the bytes. Never extract an archive-supplied path.
            copy(&mut entry)?;
            found = true;
        }
        ensure!(found, "ZIP 中没有 Windows 内核程序");
    } else {
        copy(&mut input)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        candidate
            .as_file()
            .set_permissions(std::fs::Permissions::from_mode(0o700))?;
    }
    candidate.as_file().sync_all()?;
    Ok(candidate.into_temp_path())
}

async fn probe(path: &Path, channel: Core) -> Result<String> {
    let scratch = tempfile::tempdir()?;
    let mut cmd = Command::new(path);
    cmd.arg("-v")
        .current_dir(scratch.path())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    let mut proc = cmd.spawn().context("内核无法执行，请检查操作系统和架构")?;
    let mut text = String::new();
    timeout(Duration::from_secs(8), async {
        proc.stdout
            .take()
            .context("内核未提供版本信息")?
            .take(4097)
            .read_to_string(&mut text)
            .await?;
        ensure!(
            text.len() <= 4096 && proc.wait().await?.success(),
            "读取内核版本失败"
        );
        Ok::<_, anyhow::Error>(())
    })
    .await
    .context("读取内核版本超时")??;
    let (os, arch, _) = platform(std::env::consts::OS, std::env::consts::ARCH)?;
    let mut parts = text.split_whitespace();
    ensure!(
        parts.next() == Some("Mihomo") && parts.next() == Some("Meta"),
        "请选择 Mihomo 内核"
    );
    let version = parts.next().context("内核未提供版本号")?;
    ensure!(
        version_matches(channel, version),
        "该文件不是{}内核",
        channel.label()
    );
    ensure!(
        parts.next() == Some(os) && parts.next() == Some(arch),
        "内核与当前系统或架构不匹配"
    );
    Ok(version.to_owned())
}

pub(super) async fn prepare(
    root: PathBuf,
    channel: Core,
    source: Option<PathBuf>,
) -> Result<Candidate> {
    ensure!(channel.optional(), "只支持安装稳定版或 Alpha");
    let dir = child(&root, "cores")?;
    private_dir(&dir)?;
    let (file, expected) = if let Some(path) = source {
        ensure!(path.is_file(), "请选择内核文件");
        (File::open(path).context("无法读取本地内核文件")?, None)
    } else {
        let (file, version) = download(channel, &dir).await?;
        (file, Some(version))
    };
    let path = tokio::task::spawn_blocking(move || unpack(file, &dir)).await??;
    let version = probe(&path, channel).await?;
    ensure!(
        expected.is_none_or(|v| v == version),
        "内核版本与发布信息不一致"
    );
    Ok(Candidate { path, version })
}

#[cfg(test)]
mod tests {
    use super::*;
    use flate2::{Compression, write::GzEncoder};
    use zip::{ZipWriter, write::SimpleFileOptions};

    fn asset(name: String) -> Asset {
        Asset {
            name,
            size: 3,
            digest: Some(
                "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
            ),
        }
    }

    #[test]
    fn matches_only_official_channel_platform_and_architecture() -> Result<()> {
        for (channel, version, tag) in [
            (Core::Stable, "v1.19.35", "v1.19.35"),
            (Core::Alpha, "alpha-af0c8cd", ALPHA_TAG),
        ] {
            let platforms = [
                ("macos", "aarch64", "darwin-arm64", "gz"),
                ("macos", "x86_64", "darwin-amd64-compatible", "gz"),
                ("linux", "aarch64", "linux-arm64", "gz"),
                ("linux", "x86_64", "linux-amd64-compatible", "gz"),
                ("windows", "x86", "windows-386", "zip"),
                ("windows", "x86_64", "windows-amd64-compatible", "zip"),
                ("windows", "aarch64", "windows-arm64", "zip"),
            ];
            let mut release = Release {
                tag_name: tag.into(),
                assets: vec![asset(format!("mihomo-darwin-arm64-go120-{version}.gz"))],
            };
            for (_, _, base, ext) in platforms {
                release
                    .assets
                    .push(asset(format!("mihomo-{base}-{version}.{ext}")));
            }
            for (os, arch, base, ext) in platforms {
                let (selected, v) = release.select(channel, os, arch)?;
                assert_eq!(selected.name, format!("mihomo-{base}-{version}.{ext}"));
                assert_eq!(v, version)
            }
            release.tag_name = "../invalid".into();
            assert!(release.select(channel, "macos", "aarch64").is_err());
        }
        assert!(!version_matches(Core::Stable, "alpha-1234567"));
        assert!(!version_matches(Core::Alpha, "alpha-smart-1234567"));
        Ok(())
    }

    #[tokio::test]
    async fn check_length_and_digest_before_extraction() -> Result<()> {
        let request = |bytes: &'static str| reqwest::Response::from(hyper::Response::new(bytes));
        let mut archive = asset("official".into());
        let mut verified = receive(request("abc"), &archive, tempfile::tempfile()?).await?;
        let mut data = String::new();
        verified.read_to_string(&mut data)?;
        assert_eq!(data, "abc");
        for invalid in ["ab", "abcd", "xyz"] {
            assert!(
                receive(request(invalid), &archive, tempfile::tempfile()?)
                    .await
                    .is_err()
            );
        }
        archive.digest = None;
        assert!(
            receive(request("abc"), &archive, tempfile::tempfile()?)
                .await
                .is_err()
        );
        Ok(())
    }

    #[test]
    fn unpack_without_trusting_archive_paths() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut gz = GzEncoder::new(tempfile::tempfile()?, Compression::fast());
        gz.write_all(b"fixture")?;
        let mut file = gz.finish()?;
        file.rewind()?;
        assert_eq!(std::fs::read(unpack(file, dir.path())?)?, b"fixture");
        let zip = |names: &[&str]| -> Result<File> {
            let mut out = ZipWriter::new(tempfile::tempfile()?);
            for name in names {
                out.start_file(*name, SimpleFileOptions::default())?;
                out.write_all(b"fixture")?;
            }
            let mut result = out.finish()?;
            result.rewind()?;
            Ok(result)
        };
        assert_eq!(
            std::fs::read(unpack(zip(&["mihomo.exe"])?, dir.path())?)?,
            b"fixture"
        );
        for names in [
            &["../mihomo.exe"][..],
            &["a.exe", "b.exe"],
            &["config.yaml"],
        ] {
            assert!(unpack(zip(names)?, dir.path()).is_err());
        }
        assert_eq!(std::fs::read_dir(dir.path())?.count(), 0);
        Ok(())
    }

    #[tokio::test]
    async fn failures_keep_existing_core_and_cannot_install_over_smart() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let original = Core::Stable.local_file(root)?;
        private_dir(original.parent().unwrap())?;
        std::fs::write(&original, b"original")?;
        let bad = root.join("invalid.gz");
        std::fs::write(&bad, b"\x1f\x8b\x08\x00short")?;
        for core in [Core::Smart, Core::Custom, Core::Stable] {
            assert!(
                prepare(root.to_path_buf(), core, Some(bad.clone()))
                    .await
                    .is_err()
            );
        }
        assert_eq!(std::fs::read(&original)?, b"original");
        assert_eq!(std::fs::read_dir(root.join("cores"))?.count(), 1);
        Ok(())
    }
}
