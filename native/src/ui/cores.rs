use super::*;
use crate::{config::core::Core, engine::events::Status};

#[cfg(target_os = "macos")]
pub(super) fn authorize_smart(s: State) {
    let detail = if s.running() && s.config().is_some_and(|c| c.core() == Core::Smart.id()) {
        "授权后将重启 Smart，现有连接会短暂中断。虚拟网卡设置不变。"
    } else {
        "授权后不会立即启动或更改系统路由。"
    };
    s.confirm(
        "授权 Smart",
        format!("macOS 将请求安装 NSH 的授权组件。此版本的内置 Smart 每次都会以管理员权限运行。开启手动代理时，组件可批量更新本机网络服务。{detail}"),
        Action::AuthorizeSmart { enable_tun: false },
    );
}

fn import(s: State, core: Core) {
    library::pick(
        s,
        "选择 Mihomo 程序、GZip 或 ZIP",
        false,
        move |path| {
            let name = core.label();
            let message = format!(
                "应用会运行所选程序的 -v 命令检查版本，再替换本地{name}。请只导入已核对来源的文件。内置 Smart 不受影响。\n\n{}",
                path.display()
            );
            s.confirm(
                format!("导入{name}内核"),
                message,
                Action::InstallCore(core, Some(path)),
            )
        },
    )
}

fn entry(s: State, state: &Status, channel: Core) -> View {
    let name = channel.label();
    let selected = state.config.core() == channel.id();
    let present = state.installed.contains(&channel);
    let installing = state.installing == Some(channel);
    let detail = if installing {
        "正在准备并校验…"
    } else if !present {
        "未安装"
    } else if channel == Core::Smart {
        "随应用内置"
    } else {
        "已安装"
    };
    let mut line = row()
        .min_h(px(36.))
        .flex_wrap()
        .child(label(name).w(px(80.)).font_weight(FontWeight::MEDIUM))
        .child(secondary(detail))
        .child(spacer());
    if installing {
        return line.child(button("取消安装", move || {
            s.send(Action::CancelCoreInstall)
        }));
    }
    if selected {
        line = line.child(secondary("当前").text_color(good()));
    }
    #[cfg(target_os = "macos")]
    if channel == Core::Smart && present {
        if state.smart_authorized {
            let detail = if state.smart_admin {
                "管理员运行中"
            } else {
                "管理员已授权"
            };
            line = line.child(secondary(detail).text_color(good()));
            if state.smart_admin {
                return line.child(
                    button("停止 Smart", move || s.send(Action::Stop))
                        .disabled(move || s.busy.get())
                        .tooltip(hint("撤销权限前请关闭虚拟网卡并停止 Smart")),
                );
            }
            if selected && state.config.control["tun"]["enable"] == true {
                return line.child(
                    button("取消自动开启 TUN", move || s.send(Action::Tun(false)))
                        .tooltip(hint("关闭已保存的虚拟网卡设置后即可撤销授权"))
                        .disabled(move || s.busy.get() || s.feedback.core_pending()),
                );
            }
            line = line.child(
                button("撤销授权", move || {
                    s.confirm(
                        "撤销 Smart 授权",
                        "macOS 将请求管理员确认，移除当前用户的 Smart 管理员启动组件。普通代理仍可使用。",
                        Action::RevokeSmart,
                    )
                })
                .disabled(move || s.busy.get()),
            );
        } else {
            line = line.child(
                button("授权 Smart", move || authorize_smart(s)).disabled(move || s.busy.get()),
            );
        }
    }
    if channel.optional() {
        if selected && state.pid.is_some() {
            return line.child(secondary("切换或停止内核后可以替换"));
        }
        let disabled = state.installing.is_some();
        let download = if present { "下载替换" } else { "下载" };
        line = line
            .child(
                button(download, move || {
                    let action = Action::InstallCore(channel, None);
                    if present {
                        s.confirm(
                            format!("替换{name}内核"),
                            "从 MetaCubeX 下载最新版本。校验通过后替换现有文件。",
                            action,
                        );
                    } else {
                        s.send(action);
                    }
                })
                .label(format!("{download}{name}"))
                .disabled(disabled),
            )
            .child(
                button("导入文件", move || import(s, channel))
                    .label(format!("导入{name}"))
                    .disabled(disabled),
            );
    }
    if present && !selected {
        line = line.child(
            button("使用", move || {
                s.change(Change::Settings(
                    json!({"core":channel.id(),"enableSmartCore":channel==Core::Smart}),
                ))
            })
            .label(format!("使用{name}"))
            .disabled(move || s.busy.get()),
        );
    }
    line
}

pub(super) fn choices(s: State) -> impl IntoElement {
    dynamic(move || {
        let Some(state) = s.status.get() else {
            return view();
        };
        view().gap_2()
            .children(Core::ALL.into_iter().filter(|core| {
                *core != Core::Custom || state.installed.contains(core) || state.config.core() == core.id()
            }).map(|core|entry(s, &state, core)))
            .child(secondary("稳定版和 Alpha 仅在点击下载时从 MetaCubeX 获取，也可导入本地程序或官方压缩包。安装后点「使用」切换。"))
    })
}
