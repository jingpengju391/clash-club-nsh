use super::{PLUGIN_LIMIT, Plugin};
use crate::storage::read_limited;
use anyhow::{Context, Result, ensure};
use std::{
    path::Path,
    time::{Duration, Instant},
};

pub(crate) fn inspect(path: &Path) -> Result<Plugin> {
    ensure!(
        path.extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("js")),
        "请选择 .js 主题插件"
    );
    let source =
        String::from_utf8(read_limited(path, 128 * 1024)?).context("插件需要 UTF-8 编码")?;
    compile(&source)
}

pub(super) fn compile(source: &str) -> Result<Plugin> {
    // Only JS intrinsics and the value constructors in runtime.js. No module
    // loader, application state, file, process or network functions.
    let rt = rquickjs::Runtime::new().map_err(|_| anyhow::anyhow!("无法创建主题脚本环境"))?;
    rt.set_memory_limit(16 * 1024 * 1024);
    rt.set_max_stack_size(256 * 1024);
    let deadline = Instant::now() + Duration::from_millis(250);
    rt.set_interrupt_handler(Some(Box::new(move || Instant::now() >= deadline)));
    let context =
        rquickjs::Context::full(&rt).map_err(|_| anyhow::anyhow!("无法初始化主题脚本"))?;
    let text = context.with(|ctx| -> Result<String> {
        let run: rquickjs::Function = ctx
            .eval(include_str!("runtime.js"))
            .map_err(|_| anyhow::anyhow!("无法加载主题 API"))?;
        run.call((source,)).map_err(|_| {
            if Instant::now() >= deadline {
                return anyhow::anyhow!("主题脚本运行超时，请检查循环或简化计算");
            }
            let message = ctx
                .catch()
                .as_exception()
                .and_then(|err| err.message())
                .unwrap_or_default();
            let detail: String = message
                .chars()
                .take(140)
                .filter(|c| {
                    !c.is_control()
                        && !matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
                })
                .collect();
            if detail.is_empty() {
                anyhow::anyhow!("主题脚本运行失败，请检查语法和内存用量")
            } else {
                anyhow::anyhow!("主题脚本报错 · {detail}")
            }
        })
    })?;
    ensure!(text.len() <= PLUGIN_LIMIT, "生成的主题超过 64 KiB");
    let plugin: Plugin = serde_json::from_str(&text).context("主题信息或组件不符合 API v1")?;
    plugin.validate()?;
    Ok(plugin)
}
