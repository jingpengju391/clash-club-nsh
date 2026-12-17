//! Mihomo reports parser failures on stdout as well as stderr. A rule or a
//! provider URL in its raw output can contain private subscription data.
use anyhow::{Context, Result, bail};
use std::process::Stdio;
use tokio::{
    io::{AsyncRead, AsyncReadExt},
    process::Command,
};

async fn tail(mut input: impl AsyncRead + Unpin) -> std::io::Result<Vec<u8>> {
    const LIMIT: usize = 16 * 1024;
    let mut result = Vec::new();
    let mut buf = [0; 4096];
    loop {
        let n = input.read(&mut buf).await?;
        if n == 0 {
            return Ok(result);
        }
        // Both pipes must drain even when a provider produces many warnings.
        result.drain(..(result.len() + n).saturating_sub(LIMIT));
        result.extend_from_slice(&buf[..n]);
    }
}

pub(super) async fn check(mut command: Command) -> Result<()> {
    let mut child = command
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .context("无法运行内核，请检查文件权限和系统架构")?;
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let (status, out, err) = tokio::try_join!(child.wait(), tail(stdout), tail(stderr))?;
    if status.success() {
        return Ok(());
    }
    let reason = [&err, &out].into_iter().find_map(|bytes| {
        let text = String::from_utf8_lossy(bytes);
        text.lines().rev().find_map(|line| {
            if let Ok(json) = serde_json::from_str::<serde_json::Value>(line)
                && let Some(err) = json.get("error").and_then(|v| v.as_str())
            {
                return diagnostic(err);
            }
            diagnostic(line)
        })
    });
    if let Some(reason) = reason {
        bail!("内核检查失败，{reason}");
    }
    match status.code().map(|n| n as u32) {
        Some(0xc000001d) => bail!("内核使用了处理器不支持的指令，请换用兼容版内核"),
        Some(code) if code >= 0x80000000 => bail!("内核检查进程异常退出，系统代码 0x{code:08X}"),
        Some(code) => bail!("内核检查失败（退出码 {code}），请检查运行配置和内核版本"),
        None => bail!("内核检查进程被系统终止"),
    }
}

// Only emit known categories and numeric positions. Do not echo log text,
// node names, paths, hosts or rule contents to the UI.
pub(super) fn diagnostic(line: &str) -> Option<String> {
    let lower = line.to_ascii_lowercase();
    let text = lower
        .split_once("msg=")
        .map_or(lower.as_str(), |(_, s)| s)
        .trim_matches('"');
    let position = |prefix: &str, end: char| {
        text.strip_prefix(prefix)?
            .split_once(end)?
            .0
            .parse::<u32>()
            .ok()?
            .checked_add(1)
    };
    if let Some(n) = position("rules[", ']') {
        let cause = if text.contains("rule set [") && text.contains("not found") {
            "引用了不存在的规则集"
        } else if text.contains("proxy [") && text.contains("not found") {
            "引用了不存在的节点或代理组"
        } else if text.split_once("error:").is_some_and(|(_, reason)| {
            reason.contains("mmdb") || reason.contains("geoip") || reason.contains("geosite")
        }) {
            "无法加载地理数据，请检查数据文件"
        } else {
            "格式或参数有误"
        };
        return Some(format!("运行配置的第 {n} 条规则{cause}"));
    }
    if let Some(n) = position("proxy ", ':') {
        return Some(if text.contains("proxy type") {
            format!("当前内核不支持第 {n} 个节点的协议")
        } else {
            format!("第 {n} 个节点参数有误")
        });
    }
    let reason = if text.contains("microarchitecture") || text.contains("amd64 processors with v") {
        "当前处理器不支持此内核，请换用兼容版内核"
    } else if text.contains("permission denied") || text.contains("access is denied") {
        "内核无法读写配置或资源文件，请检查目录权限"
    } else if text.contains("duplicate name") {
        "节点或代理组重名，请检查订阅和覆写"
    } else if text.contains("loop is detected") || text.contains("circular references") {
        "代理组或子规则存在循环引用"
    } else if text.starts_with("proxy group") && text.contains("not found") {
        "代理组引用了不存在的节点、分组或代理提供者"
    } else if text.starts_with("proxy group") {
        "代理组配置有误，请检查分组类型和节点列表"
    } else if text.contains("proxy provider") || text.contains("rule provider") {
        "提供者配置有误，请检查来源、格式和文件路径"
    } else if text.contains("mmdb") || text.contains("geosite") || text.contains("geoip") {
        "地理数据加载失败，请检查数据文件与网络"
    } else if text.contains("nameserver") || text.contains("dns configuration") {
        "DNS 配置有误，请检查解析服务器和 DNS 覆写"
    } else if text.contains("yaml:") {
        if let Some(n) = text
            .split_once("line ")
            .and_then(|(_, s)| s.split_once(':'))
            .and_then(|(n, _)| n.parse::<u32>().ok())
        {
            return Some(format!("运行配置第 {n} 行的 YAML 格式或字段类型有误"));
        }
        "运行配置的 YAML 格式或字段类型有误"
    } else {
        return None;
    };
    Some(reason.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_explain_the_field_without_returning_subscription_data() {
        for (log, hint) in [
            (
                "level=error msg=\"rules[37] [MATCH,private] error: proxy [private] not found\"",
                "第 38 条规则",
            ),
            ("proxy 0: unsupport proxy type: private", "第 1 个节点"),
            ("proxy group[0]: private: 'private' not found", "代理组引用"),
            ("yaml: unmarshal errors: line 42: private", "第 42 行"),
            (
                "level=error msg=\"rules[8637] [GEOIP,CN,DIRECT] error: can't remove invalid MMDB: private\"",
                "第 8638 条规则无法加载地理数据",
            ),
            (
                "rules[0] [GEOIP,private,DIRECT] error: invalid parameter",
                "第 1 条规则格式或参数有误",
            ),
            (
                "can't download MMDB: https://example.invalid/?token=private",
                "地理数据",
            ),
            (
                "This program can only be run on AMD64 processors with v2 microarchitecture support.",
                "处理器",
            ),
        ] {
            let msg = diagnostic(log).unwrap();
            assert!(msg.contains(hint) && !msg.contains("private"), "{msg}");
        }
        assert!(diagnostic("configuration file /private/file.yaml test failed").is_none());
    }

    #[tokio::test]
    async fn output_is_bounded_and_retains_the_error() {
        let mut log = vec![b'x'; 200_000];
        log.extend_from_slice(b"\nrules[3] error");
        let out = tail(&log[..]).await.unwrap();
        assert!(out.len() <= 16 * 1024 && out.ends_with(b"rules[3] error"));
    }
}
