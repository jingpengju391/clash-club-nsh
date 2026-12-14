use super::*;
use nsh_core::element::ClipboardWrite;

#[derive(Clone, Copy)]
enum Client {
    Token,
    Codex,
    Claude,
    Cursor,
    VsCode,
}

fn endpoint(app: &Value) -> String {
    format!(
        "http://127.0.0.1:{}/mcp",
        app["mcpPort"].as_u64().unwrap_or(28765)
    )
}

impl Client {
    fn snippet(self, app: &Value) -> String {
        let url = endpoint(app);
        let secret = string(app, "mcpToken");
        let bearer = format!("Bearer {secret}");
        let mut target = json!({"type":"http","url":url,"headers":{"Authorization":bearer}});
        let data = match self {
            Self::Token => return secret.to_owned(),
            Self::Codex => {
                return format!(
                    "[mcp_servers.clash-party]\nurl = {}\nhttp_headers = {{ Authorization = {} }}\n",
                    json!(url),
                    json!(bearer)
                );
            }
            Self::Cursor => {
                target.as_object_mut().unwrap().shift_remove("type");
                json!({"mcpServers":{"clash-party":target}})
            }
            Self::Claude => json!({"mcpServers":{"clash-party":target}}),
            Self::VsCode => json!({"servers":{"clash-party":target}}),
        };
        serde_json::to_string_pretty(&data).unwrap()
    }

    fn button(self, s: State, title: &'static str) -> View {
        button(title, move || {
            let Some(c) = s.config().filter(|c| c.app["mcpEnabled"] == true) else {
                return;
            };
            let text = self.snippet(&c.app);
            spawn(async move {
                match set_clipboard_text(text).await {
                    ClipboardWrite::Failed => s.error("无法写入系统剪贴板".into()),
                    ClipboardWrite::Requested => s.notify("已请求系统复制，请仅交给可信客户端"),
                    ClipboardWrite::Written => {
                        s.notify("已复制，内容包含访问令牌，请仅交给可信客户端")
                    }
                }
            });
        })
    }
}

fn access(s: State) -> View {
    let writes = move || {
        s.config()
            .is_some_and(|c| c.app["mcpEnabled"] == true && c.app["mcpAllowWrites"] == true)
    };
    let auto = move || writes() && s.config().is_some_and(|c| c.app["mcpAutoApprove"] == true);
    let enable = move || {
        let action = Change::Settings(json!({"mcpAllowWrites":!writes(),"mcpAutoApprove":false}));
        if writes() {
            s.change(action)
        } else {
            s.confirm(
                "允许 MCP 编辑和操作",
                "持有令牌的本机客户端可请求修改配置和操作内核。默认每次都需本机确认。",
                Action::Change(action),
            )
        }
    };
    let approve = move || {
        let action = Action::Change(Change::Settings(json!({"mcpAutoApprove":!auto()})));
        if auto() {
            s.send(action)
        } else {
            s.confirm(
                "允许免确认写入",
                "持有令牌的客户端可直接编辑配置、重载或重启内核。",
                action,
            )
        }
    };
    view()
        .gap_2()
        .child(
            row()
                .child(secondary(move || endpoint(&s.config().unwrap().app)))
                .child(spacer())
                .child(Client::Token.button(s, "复制令牌")),
        )
        .child(secondary(
            "复制客户端配置片段。片段包含访问令牌，请合并到可信客户端的配置中。",
        ))
        .child(
            row()
                .flex_wrap()
                .child(Client::Codex.button(s, "Codex"))
                .child(Client::Claude.button(s, "Claude Code"))
                .child(Client::Cursor.button(s, "Cursor"))
                .child(Client::VsCode.button(s, "VS Code")),
        )
        .child(setting(
            "允许 MCP 编辑和操作",
            "默认只读。写入前会显示操作和目标。",
            toggle("允许 MCP 编辑和操作", writes, enable),
        ))
        .child(setting(
            "MCP 操作免确认",
            "仅对已获写权限的客户端生效",
            toggle("MCP 操作免确认", auto, approve).disabled(move || !writes()),
        ))
}

pub(super) fn settings(s: State) -> View {
    let c = s.config().unwrap();
    let port = signal(c.app["mcpPort"].as_u64().unwrap_or(28765).to_string());
    let token = signal(string(&c.app, "mcpToken").to_owned());
    let enabled = move || s.config().is_some_and(|c| c.app["mcpEnabled"] == true);
    let save = move || {
        let Ok(number) = port.get_untracked().parse::<u16>() else {
            s.error("MCP 端口应为 1024 至 65535".into());
            return;
        };
        let mut value = token.get_untracked();
        if value.is_empty() {
            value = format!(
                "{}{}",
                uuid::Uuid::new_v4().simple(),
                uuid::Uuid::new_v4().simple()
            );
            token.set(value.clone());
        }
        let mut patch = json!({"mcpEnabled":true,"mcpPort":number,"mcpToken":value});
        if !enabled() || string(&s.config().unwrap().app, "mcpToken") != value {
            patch["mcpAllowWrites"] = json!(false);
            patch["mcpAutoApprove"] = json!(false);
        }
        s.change(Change::Settings(patch))
    };
    let toggle_service = move || {
        if enabled() {
            s.change(Change::Settings(
                json!({"mcpEnabled":false,"mcpAllowWrites":false,"mcpAutoApprove":false}),
            ))
        } else {
            save()
        }
    };
    section("MCP")
        .child(setting(
            "本机 MCP 服务",
            "仅监听 127.0.0.1，首次开启自动生成令牌",
            toggle("本机 MCP 服务", enabled, toggle_service),
        ))
        .child(
            row()
                .items_end()
                .child(field("MCP 端口", "28765", port, false).w(px(112.)))
                .child(field("访问令牌", "留空自动生成", token, true).flex_1())
                .child(button("保存并启用", save)),
        )
        .child(when(enabled, move || access(s)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn client_formats() {
        let app = json!({"mcpPort":9876,"mcpToken":"sample"});
        assert!(
            Client::Codex
                .snippet(&app)
                .contains("[mcp_servers.clash-party]")
        );
        for agent in [Client::VsCode, Client::Cursor, Client::Claude] {
            let value: Value = serde_json::from_str(&agent.snippet(&app)).unwrap();
            let entry = &value[if matches!(agent, Client::VsCode) {
                "servers"
            } else {
                "mcpServers"
            }]["clash-party"];
            assert_eq!(entry["url"], "http://127.0.0.1:9876/mcp");
            assert_eq!(entry["headers"]["Authorization"], "Bearer sample");
        }
    }
}
