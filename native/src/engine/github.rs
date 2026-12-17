//! Read metadata from GitHub and stream the exact release asset into a private file.
use crate::config::subscription::read_body;
use anyhow::{Context, Result, ensure};
use futures_util::StreamExt;
use reqwest::Client;
use ring::digest;
use serde::{Deserialize, de::DeserializeOwned};
use std::{
    fs::File,
    io::{BufWriter, Seek, Write},
    time::Duration,
};

#[derive(Deserialize)]
pub(super) struct Asset {
    pub name: String,
    pub digest: Option<String>,
    pub size: u64,
}

impl Asset {
    fn checksum(&self) -> Result<&str> {
        ensure!(
            (1..=128 * 1024 * 1024).contains(&self.size),
            "下载包大小异常"
        );
        self.digest
            .as_deref()
            .and_then(|d| d.strip_prefix("sha256:"))
            .filter(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
            .context("GitHub 未提供可用的 SHA-256")
    }

    fn from_checksum(name: String, size: u64, data: &[u8]) -> Result<Self> {
        let hash = std::str::from_utf8(data)?
            .trim_end_matches(['\r', '\n'])
            .strip_suffix(&format!("  {name}"))
            .context("校验文件与所选安装包不一致")?;
        let asset = Self {
            name,
            size,
            digest: Some(format!("sha256:{hash}")),
        };
        asset.checksum()?;
        Ok(asset)
    }
}

pub(super) fn client() -> Result<Client> {
    Ok(Client::builder()
        .user_agent(concat!("Clash-Party-Native/", env!("CLASH_PARTY_VERSION")))
        .https_only(true)
        .no_gzip()
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(180))
        .build()?)
}

pub(super) async fn release<T: DeserializeOwned>(
    client: &Client,
    repo: &'static str,
    endpoint: &'static str,
) -> Result<T> {
    let response = client
        .get(format!(
            "https://api.github.com/repos/{repo}/releases/{endpoint}"
        ))
        .timeout(Duration::from_secs(30))
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("无法连接 GitHub，请检查网络")?;
    let data = read_body(response, 2 * 1024 * 1024)
        .await
        .context("读取 GitHub 发布信息失败")?;
    serde_json::from_slice(&data).context("无法解析 GitHub 发布信息")
}

fn asset_url(repo: &str, tag: &str, name: &str) -> String {
    format!("https://github.com/{repo}/releases/download/{tag}/{name}")
}

/// The NSH release job publishes the exact output of sha256sum beside
/// each package. These public links don't need an API token or API quota.
pub(super) async fn published_asset(
    client: &Client,
    repo: &'static str,
    tag: &str,
    name: String,
) -> Result<Asset> {
    let url = asset_url(repo, tag, &name);
    let timeout = Duration::from_secs(30);
    let (head, checksum) = tokio::try_join!(
        client.head(&url).timeout(timeout).send(),
        client.get(format!("{url}.sha256")).timeout(timeout).send()
    )
    .map_err(|e| e.without_url())
    .context("无法读取发布文件，请检查网络")?;
    ensure!(
        head.status().is_success(),
        "未找到当前系统的安装包，HTTP {}",
        head.status()
    );
    let size = head
        .headers()
        .get(reqwest::header::CONTENT_LENGTH)
        .and_then(|v| v.to_str().ok()?.parse().ok())
        .context("无法读取安装包大小")?;
    let data = read_body(checksum, 1024)
        .await
        .context("无法获取 SHA-256 校验文件")?;
    Asset::from_checksum(name, size, &data)
}

// Callers match the exact release tag and filename. Never follow a download
// URL supplied in a subscription, the app settings or the release's notes.
pub(super) async fn download(
    client: &Client,
    repo: &'static str,
    tag: &str,
    asset: &Asset,
    file: File,
    progress: impl FnMut(u8),
) -> Result<File> {
    let url = asset_url(repo, tag, &asset.name);
    let response = client
        .get(url)
        .send()
        .await
        .map_err(|e| e.without_url())
        .context("从 GitHub 下载失败，请检查网络")?;
    receive(response, asset, file, progress).await
}

async fn receive(
    response: reqwest::Response,
    asset: &Asset,
    mut file: File,
    mut progress: impl FnMut(u8),
) -> Result<File> {
    let expected = asset.checksum()?;
    ensure!(
        response.status().is_success(),
        "下载失败，HTTP {}",
        response.status()
    );
    let mut stream = response.bytes_stream();
    let mut hash = digest::Context::new(&digest::SHA256);
    let mut size = 0;
    let mut last = 0;
    {
        let mut out = BufWriter::with_capacity(128 * 1024, &mut file);
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| e.without_url())?;
            size += chunk.len() as u64;
            ensure!(size <= asset.size, "下载包超过公布的大小");
            let percent = (size * 100 / asset.size) as u8;
            if percent >= last + 2 || (percent == 100 && last < 100) {
                last = percent;
                progress(percent);
            }
            hash.update(&chunk);
            out.write_all(&chunk)?;
        }
        out.flush()?;
    }
    ensure!(size == asset.size, "下载不完整，请重试");
    let actual = hash
        .finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    ensure!(
        actual.eq_ignore_ascii_case(expected),
        "下载包 SHA-256 不匹配，已取消安装"
    );
    file.rewind()?;
    Ok(file)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn require_the_published_checksum_to_name_this_package() -> Result<()> {
        let hash = "a".repeat(64);
        let parse =
            |text: &str, size| Asset::from_checksum("app.zip".into(), size, text.as_bytes());
        let line = format!("{hash}  app.zip\n");
        assert_eq!(parse(&line, 42)?.checksum()?, hash);
        assert!(parse(&line, 0).is_err());
        assert!(parse(&line, 128 * 1024 * 1024 + 1).is_err());
        for bad in [
            format!("{hash}  other.zip"),
            format!("{line}{line}"),
            "xyz  app.zip".into(),
        ] {
            assert!(parse(&bad, 42).is_err());
        }
        Ok(())
    }

    #[tokio::test]
    async fn check_length_and_digest_before_extraction() -> Result<()> {
        let request = |bytes: &'static str| reqwest::Response::from(hyper::Response::new(bytes));
        let mut archive = Asset {
            name: "test.zip".into(),
            size: 3,
            digest: Some(
                "sha256:ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into(),
            ),
        };
        let mut verified = receive(request("abc"), &archive, tempfile::tempfile()?, |_| {}).await?;
        let mut data = String::new();
        verified.read_to_string(&mut data)?;
        assert_eq!(data, "abc");
        for invalid in ["ab", "abcd", "xyz"] {
            assert!(
                receive(request(invalid), &archive, tempfile::tempfile()?, |_| {})
                    .await
                    .is_err()
            );
        }
        archive.digest = None;
        assert!(
            receive(request("abc"), &archive, tempfile::tempfile()?, |_| {})
                .await
                .is_err()
        );
        Ok(())
    }
}
