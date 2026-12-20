use super::*;
use crate::engine::{
    mesh::{Peer, Request},
    tools::Tool,
};

fn action(request: Request) -> Action {
    Action::Tool(Tool::Mesh(request))
}

fn peer_row(s: State, peer: &Peer) -> View {
    let ping = peer.target.clone();
    let target = peer.target.clone();
    let name = if peer.name.is_empty() {
        peer.addr().to_string()
    } else {
        peer.name.clone()
    };
    let status = if peer.selected {
        "当前出口"
    } else if peer.online {
        "在线"
    } else {
        "未确认在线"
    };
    let mut line = row().flex_wrap().child(
        view()
            .flex_1()
            .min_w(px(100.))
            .child(label(name.clone()).truncate())
            .child(secondary(format!("{} · {status}", peer.addr()))),
    );
    line = line.child(button("探测延迟", move || {
        s.send(action(Request::Ping(ping.clone())))
    }));
    if peer.exit && !peer.selected {
        let addr = peer.addr();
        let check = if peer.online {
            ""
        } else {
            "将先探测设备，无法连通时保留当前出口。"
        };
        line = line.child(button("设为出口", move || {
            s.confirm(
                "切换组网出口",
                format!(
                    "将当前 Tailscale 网络的出口切换到 {name}（{addr}）。{check}请只使用可信设备。"
                ),
                action(Request::SetExit(Some(target.clone()))),
            )
        }));
    }
    line
}

fn login_actions(s: State, status: &crate::engine::mesh::Status, mut actions: View) -> View {
    match status.state.as_str() {
        "needsLogin" if status.login == "ready" => actions
            .child(primary_button("在浏览器中登录", move || {
                s.send(action(Request::OpenLogin))
            })),
        "needsLogin" if matches!(status.login.as_str(), "idle" | "failed") => {
            actions.child(button("请求登录链接", move || {
                s.send(action(Request::Login))
            }))
        }
        "running" | "needsApproval" => {
            actions=actions.child(button("退出组网登录",move||{
                s.confirm("退出组网登录","此设备将退出当前网络，连接可能中断。如使用自动登录密钥，请同时检查本机内核 YAML。",action(Request::Logout))
            }));
            if status.has_exit {
                actions = actions.child(button("清除出口", move || {
                    s.confirm(
                        "清除组网出口",
                        "当前 Tailscale 网络将停止使用出口设备。",
                        action(Request::SetExit(None)),
                    )
                }));
            }
            actions
        }
        _ => actions,
    }
}

fn devices(s: State, expanded: Signal<bool>, offset: Signal<usize>, enabled: bool) -> View {
    if !s.running() {
        return view().child(secondary("启动内核后可查看设备和登录状态。"));
    }
    let status = s.mesh.get();
    let actions = row().flex_wrap().child(button("刷新组网状态", move || {
        s.send(action(Request::Refresh))
    }));
    let mut body = view().gap_2().child(secondary(status.description()));
    if !enabled {
        return body.child(actions);
    }
    if let Some(own) = &status.own {
        body = body.child(
            label(format!(
                "{} · 本机 {} · {}",
                status.name,
                own.name,
                own.addr()
            ))
            .truncate(),
        );
    }
    body = body.child(login_actions(s, &status, actions));
    if status.state != "running" {
        return body;
    }
    let count = status.peers.len();
    body = body.child(disclosure(
        format!("组网设备（{}）", status.count),
        move || expanded.get(),
        move || expanded.update(|v| *v = !*v),
    ));
    if !expanded.get() {
        return body;
    }
    const PAGE: usize = 10;
    let start = offset.get().min(count.saturating_sub(1) / PAGE * PAGE);
    let end = (start + PAGE).min(count);
    if count < status.count {
        body = body.child(secondary(format!("仅列出前 {count} 个地址可用的设备")));
    }
    for peer in &status.peers[start..end] {
        body = body.child(peer_row(s, peer));
    }
    if count > PAGE {
        let previous = button("上一页", move || offset.set(start.saturating_sub(PAGE)))
            .disabled(move || start == 0);
        let next = button("下一页", move || offset.set(end)).disabled(move || end >= count);
        body = body.child(
            row()
                .child(previous)
                .child(secondary(format!("{}–{} / {count}", start + 1, end)))
                .child(next),
        );
    }
    body
}

pub(super) fn settings(s: State) -> View {
    let expanded = signal(false);
    let offset = signal(0usize);
    let enabled = move || {
        s.config()
            .is_some_and(|c| c.control["mesh"]["tailscale"]["enable"] == true)
    };
    let switch = toggle("启用组网", enabled, move || {
        let on = !enabled();
        let (title, note) = if on {
            (
                "启用 Tailscale",
                "内核将联系组网控制服务器，登录后可改变设备间的路由和名称解析。请先核对本机组网设置。",
            )
        } else {
            (
                "停用 Tailscale",
                "停止组网，保留本机登录状态。如需移除设备，请先退出登录。",
            )
        };
        s.confirm(
            title,
            note,
            Action::Change(Change::Set(json!({"mesh":{"tailscale":{"enable":on}}}))),
        );
    });
    section("Tailscale 组网")
        .child(setting(
            "启用组网",
            "使用本机内核 YAML 中的组网设置，状态保存在内核工作目录。",
            switch,
        ))
        .child(dynamic_view(move || {
            devices(s, expanded, offset, enabled())
        }))
}
