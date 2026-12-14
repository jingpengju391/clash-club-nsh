mod activity;
mod aggregate;
mod cores;
mod forms;
mod library;
mod local;
mod mcp;
mod overview;
mod proxies;
mod settings;
mod sidebar;
mod state;
mod style;
#[cfg(test)]
mod tests;

use crate::{
    config::{Catalog, Document, Kind, array, string},
    engine::events::{Action, Change, Page},
};
use nsh_core::{
    desktop::TrayTitleRun,
    element::desktop::{MenuItem, quit, set_tray, tray as app_tray},
    prelude::*,
};
use serde_json::{Value, json};
use state::Panel;
pub(crate) use state::State;
use style::*;

impl Page {
    pub(super) fn title(self) -> &'static str {
        match self {
            Self::Overview => "网络概览",
            Self::Profiles => "订阅管理",
            Self::Proxies => "代理组",
            Self::Connections => "连接",
            Self::Traffic => "流量统计",
            Self::Rules => "规则",
            Self::Providers => "外部资源",
            Self::Logs => "日志",
            Self::Overrides => "覆写",
            Self::Core => "内核设置",
            Self::Proxy => "系统代理",
            Self::Tun => "虚拟网卡",
            Self::Dns => "DNS",
            Self::Sniffer => "域名嗅探",
            Self::Settings => "应用设置",
        }
    }

    fn path(self) -> &'static str {
        match self {
            Self::Overview => "M3 12h4l3-8 4 16 3-8h4",
            Self::Profiles => "M4 4h16v16H4zM8 9h8M8 14h5",
            Self::Proxies => {
                "M8 4h8M4 8v8M8 20h8M20 8v8M3 3h4v4H3zM17 3h4v4h-4zM3 17h4v4H3zM17 17h4v4h-4zM9 12h6M12 9v6"
            }
            Self::Connections => {
                "M10 13a5 5 0 0 0 7 0l3-3a5 5 0 0 0-7-7l-2 2M14 11a5 5 0 0 0-7 0l-3 3a5 5 0 0 0 7 7l2-2"
            }
            Self::Traffic => "M3 20h18M5 16v-5M12 16V4M19 16V8",
            Self::Rules => {
                "M12 20V9M7 4l5 5 5-5M4 4a2 2 0 1 1 4 0 2 2 0 1 1-4 0M16 4a2 2 0 1 1 4 0 2 2 0 1 1-4 0M10 20a2 2 0 1 1 4 0 2 2 0 1 1-4 0"
            }
            Self::Providers => "M3 7l9-4 9 4-9 4zM3 12l9 4 9-4M3 17l9 4 9-4",
            Self::Logs => "M5 3h11l3 3v15H5zM9 9h6M9 13h6M9 17h4",
            Self::Overrides => "M4 20l5-1L21 7l-4-4L5 15zM14 6l4 4M4 8V4h5M15 20h5v-5",
            Self::Core => {
                "M5 5h14v14H5zM9 9h6v6H9zM9 2v3M15 2v3M9 19v3M15 19v3M2 9h3M2 15h3M19 9h3M19 15h3"
            }
            Self::Proxy => "M3 12a9 9 0 1 0 18 0 9 9 0 1 0-18 0M3 12h18M12 3q-8 9 0 18 8-9 0-18",
            Self::Tun => "M3 4h18v12H3zM12 16v4M8 20h8M7 10h3l2-3 2 6 2-3h2",
            Self::Dns => "M4 4h16v6H4zM4 14h16v6H4zM7 7h1M7 17h1",
            Self::Sniffer => "M3 10a7 7 0 1 0 14 0 7 7 0 1 0-14 0M15 15l6 6M7 10h2l1-2 2 4 1-2",
            Self::Settings => {
                "M9 3l1-1h4l1 3 3 1 2-1 2 4-2 2v2l2 2-2 4-3-1-2 1-1 3h-4l-1-3-3-1-2 1-2-4 2-2v-2L2 9l2-4 3 1 2-1zM9 12a3 3 0 1 0 6 0 3 3 0 1 0-6 0"
            }
        }
    }

    fn content(self, s: State) -> View {
        match self {
            Self::Overview => overview::page(s),
            Self::Profiles => library::library(s, Kind::Profile),
            Self::Overrides => library::library(s, Kind::Override),
            Self::Proxies => proxies::page(s),
            Self::Connections => activity::connections(s),
            Self::Logs => activity::logs(s),
            Self::Rules => activity::rules(s),
            Self::Providers => activity::providers(s),
            Self::Traffic => activity::usage(s),
            other => settings::page(s, other),
        }
    }
}

pub(crate) fn tray(s: State) {
    let icon = logo(true);
    effect(move || {
        let running = s.running();
        let proxy = s.system_proxy();
        let tun = s.tun();
        let speed = if s.tray_speed.get() && running {
            let v = s.speed.get();
            Some(TrayTitleRun::new(format!(
                " ↓ {}  ↑ {}",
                rate(v.down),
                rate(v.up)
            )))
        } else {
            None
        };
        let show = move || s.show();
        let mut entries = vec![
            MenuItem::new("打开 Clash Party").on_select(show),
            MenuItem::separator(),
            MenuItem::new(if running {
                "停止内核"
            } else {
                "启动内核"
            })
            .on_select(move || s.start_stop()),
        ];
        if running {
            entries.push(
                MenuItem::new("系统代理")
                    .checked(proxy)
                    .on_select(move || s.send(Action::SystemProxy(!proxy))),
            );
            entries.push(MenuItem::new("虚拟网卡").checked(tun).on_select(move || {
                s.show();
                settings::toggle_tun(s)
            }));
            let mode = s
                .config()
                .map(|c| string(&c.control, "mode").to_owned())
                .unwrap_or_default();
            entries.push(MenuItem::submenu(
                "代理模式",
                MODES.map(|(key, title)| {
                    MenuItem::new(title)
                        .checked(mode == key)
                        .on_select(move || s.set_mode(key))
                }),
            ));
            entries.push(MenuItem::new("切换节点…").on_select(move || {
                s.goto(Page::Proxies);
                s.show()
            }));
        }
        entries.push(MenuItem::separator());
        entries.push(MenuItem::new("退出 Clash Party").on_select(move || s.quit()));
        set_tray(
            app_tray()
                .icon(icon.clone())
                .title(speed)
                .tooltip(if running {
                    "Clash Party · 运行中"
                } else {
                    "Clash Party · 已停止"
                })
                .menu(entries)
                .on_click(move |_| s.show()),
        );
    });
}

const MODES: [(&str, &str); 3] = [("rule", "规则"), ("global", "全局"), ("direct", "直连")];

fn modes(s: State) -> View {
    row()
        .p(px(4.))
        .gap(px(3.))
        .bg(surface())
        .rounded(px(11.))
        .children(MODES.map(|(key, title)| {
            let active = move || s.config().is_some_and(|c| c.control["mode"] == key);
            control(title, move || s.set_mode(key))
                .accessibility_state(move || selected_state(active()))
                .flex_1()
                .h(px(30.))
                .items_center()
                .justify_center()
                .bg(move || if active() { primary() } else { surface() })
                .hover(|h| h.opacity(0.8))
                .child(
                    label(title)
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || if active() { on_primary() } else { muted() }),
                )
        }))
}

fn titlebar(s: State, page: Page) -> View {
    row()
        .window_drag(true)
        .h(px(41.))
        .flex_shrink_0()
        .pl(px(10.))
        .pr(px(5.))
        .gap(px(3.))
        .border_b_1()
        .border_color(border())
        .child(
            heading(if page == Page::Proxies {
                "代理组与节点"
            } else {
                page.title()
            })
            .text_size(px(14.))
            .font_weight(FontWeight::SEMIBOLD)
            .flex_1()
            .truncate(),
        )
        .child(when(
            move || page == Page::Proxies,
            move || proxies::options(s),
        ))
        .child(when(move || s.busy.get(), || secondary("处理中…")))
        .child(
            when(
                move || s.running(),
                move || {
                    icon_button("停止内核", "M6 6h12v12H6z", muted(), move || {
                        s.start_stop()
                    })
                },
            )
            .otherwise(move || {
                button("启动内核", move || s.start_stop())
                    .min_h(px(28.))
                    .py(px(2.))
                    .text_color(accent())
            }),
        )
        .child(
            icon_button(
                "窗口置顶",
                "M9 3h6M10 3l-1 8-3 3v1h12v-1l-3-3-1-8M12 15v6",
                move || if s.pinned.get() { accent() } else { ink() },
                move || s.pinned.update(|v| *v = !*v),
            )
            .accessibility_state(move || nsh_core::AccessibilityState {
                pressed: Some(if s.pinned.get() {
                    nsh_core::Checked::True
                } else {
                    nsh_core::Checked::False
                }),
                ..Default::default()
            }),
        )
}

pub(crate) fn shell(s: State) -> View {
    view()
        .size_full()
        .bg(style::canvas())
        .text_color(ink())
        .flex_row()
        .child(when(
            move || s.panel.with(|p| p.is_none()),
            move || sidebar::rail_view(s),
        ))
        .child(
            view()
                .flex_1()
                .h_full()
                .min_w(px(0.))
                .pt(move || {
                    px(if s.panel.with(Option::is_some) && cfg!(target_os="macos") {
                        30.
                    } else {
                        0.
                    })
                })
                .child(when(
                    move || s.panel.with(Option::is_none) && !s.offline.get(),
                    move || dynamic(move || titlebar(s, s.page.get())),
                ))
                .child(dynamic(move || {
                    if let Some((id, details)) = s.approval.get() {
                        return card()
                            .child(heading("MCP 请求操作"))
                            .child(scroll().max_h(px(126.)).child(label(details)))
                            .child(
                                row()
                                    .child(button("拒绝", move || {
                                        s.send(Action::McpDecision(id, false))
                                    }))
                                    .child(destructive("允许本次操作", move || {
                                        s.send(Action::McpDecision(id, true))
                                    })),
                            );
                    }
                    let Some((error, msg)) = s.notice.get() else {
                        return view().h(px(0.));
                    };
                    row()
                        .px_3()
                        .py_1()
                        .rounded(px(10.))
                        .bg(if error { danger_bg() } else { ok_bg() })
                        .child(
                            label(msg)
                                .flex_1()
                                .text_color(if error { danger() } else { good() })
                                .role(if error {
                                    AccessibilityRole::Alert
                                } else {
                                    AccessibilityRole::Summary
                                }),
                        )
                        .child(button("关闭", move || s.notice.set(None)))
                }))
                .child(dynamic(move || {
                    if s.offline.get() && !s.busy.get(){
                        return card().child(heading("无法打开工作目录"))
                            .child(secondary("请检查配置文件和目录权限，并确认没有另一个原生版实例在使用此目录。"))
                            .child(row().child(button("打开数据目录",move||{
                                if let Ok(path)=crate::storage::data_dir(){spawn(async move{if let Err(e)=open_path(path).await{s.error(e)}});}
                            })).child(button("退出",move||s.quit())))
                    }
                    if let Some(panel) = s.panel.get() {
                        return forms::panel(s, panel).p(px(14.));
                    }
                    let page = s.page.get();
                    let margin = if page == Page::Proxies { 7. } else { 14. };
                    view()
                        .flex_1()
                        .min_h(px(0.))
                        .p(px(margin))
                        .child(when(
                            move || s.status.with(|v| v.is_some()),
                            move || page.content(s),
                        ))
                })),
        )
}
