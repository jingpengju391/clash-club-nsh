//! Plugins management page (Node right-click plugins + cpx-plugin/2 airport plugins)
//! and structured modal view for node plugin results.
use super::*;
use crate::engine::plugins::{
    BadgeTone, NodePlugin, NodePluginResult, PluginAction, ProviderPlugin, ProviderStatus,
};
use nsh_core::file_dialog::{FileFilter, OpenDialog};
use std::sync::Arc;

fn pick_file(
    title: &'static str,
    ext: &'static str,
    send: impl FnOnce(std::path::PathBuf) + 'static,
) {
    spawn(async move {
        let dialog = OpenDialog::files()
            .title(title)
            .filter(FileFilter::new(ext, [ext]));
        if let Ok(Some(paths)) = pick_paths(dialog).await
            && let Some(path) = paths.into_iter().next()
        {
            send(path);
        }
    });
}

fn badge_view(label_text: String, tone: BadgeTone) -> View {
    let fg_color = match tone {
        BadgeTone::Good => good(),
        BadgeTone::Warn => accent(),
        BadgeTone::Danger => danger(),
        BadgeTone::Neutral => muted(),
    };
    view()
        .px(px(8.))
        .py(px(3.))
        .rounded(px(999.))
        .bg(inset())
        .child(
            label(label_text)
                .text_size(px(11.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(fg_color),
        )
}

fn node_plugin_row(s: State, plugin: NodePlugin) -> View {
    let id_toggle = plugin.id.clone();
    let id_remove = plugin.id.clone();
    let enabled = plugin.enabled;
    let builtin = plugin.builtin;
    let name = plugin.name.clone();
    let desc = if plugin.description.is_empty() {
        format!("ID: {}", plugin.id)
    } else {
        plugin.description.clone()
    };
    let mut actions = row().gap(px(8.)).items_center();
    if !builtin {
        let name_del = name.clone();
        actions = actions.child(
            button("删除", move || {
                s.confirm(
                    format!("删除「{name_del}」"),
                    "删除后该自定义节点插件将从右键菜单移除。",
                    Action::Plugin(PluginAction::RemoveNodePlugin(id_remove.clone())),
                );
            })
            .disabled(move || s.busy.get()),
        );
    }
    actions = actions.child(
        toggle(
            "切换节点插件",
            move || enabled,
            move || {
                s.send(Action::Plugin(PluginAction::ToggleNodePlugin(
                    id_toggle.clone(),
                    !enabled,
                )))
            },
        )
        .label(format!("切换节点插件 {name}"))
        .disabled(move || s.busy.get()),
    );
    row()
        .py(px(10.))
        .gap(px(12.))
        .items_center()
        .child(
            view()
                .flex_1()
                .min_w(px(0.))
                .gap(px(3.))
                .child(
                    row()
                        .gap(px(6.))
                        .items_center()
                        .child(label(name).font_weight(FontWeight::MEDIUM).truncate())
                        .child(badge_view(
                            if builtin {
                                "内置".into()
                            } else {
                                "自定义 JS".into()
                            },
                            if builtin {
                                BadgeTone::Neutral
                            } else {
                                BadgeTone::Good
                            },
                        )),
                )
                .child(secondary(desc).text_size(px(12.)).truncate()),
        )
        .child(actions)
}

fn node_plugins_tab(s: State) -> View {
    let header = card().p(px(16.)).gap(px(10.)).child(
        row()
            .gap(px(12.))
            .items_center()
            .child(
                view()
                    .flex_1()
                    .gap(px(4.))
                    .child(heading("右键节点插件"))
                    .child(secondary(
                        "在「代理组」页面右键任意节点，即可快速调用已启用的插件探测出口纯净度、流媒体解锁或运行自定义 JS 脚本。",
                    )),
            )
            .child(
                primary_button("导入 JS 插件", move || {
                    pick_file("选择节点插件 (.js)", "js", move |path| {
                        s.send(Action::Plugin(PluginAction::ImportNodePlugin(path)));
                    });
                })
                .disabled(move || s.busy.get()),
            ),
    );

    let list = dynamic(move || {
        let snapshot = s.plugins.get();
        let builtins: Vec<_> = snapshot
            .node_plugins
            .iter()
            .filter(|p| p.builtin)
            .cloned()
            .collect();
        let custom: Vec<_> = snapshot
            .node_plugins
            .iter()
            .filter(|p| !p.builtin)
            .cloned()
            .collect();

        let mut builtin_card = card()
            .p(px(16.))
            .gap(px(2.))
            .child(secondary("内置探测插件").text_size(px(12.)).mb(px(4.)));
        for (idx, plugin) in builtins.into_iter().enumerate() {
            if idx > 0 {
                builtin_card = builtin_card.child(view().h(px(1.)).bg(border()));
            }
            builtin_card = builtin_card.child(node_plugin_row(s, plugin));
        }

        let mut custom_card = card()
            .p(px(16.))
            .gap(px(2.))
            .child(secondary("自定义脚本插件").text_size(px(12.)).mb(px(4.)));
        if custom.is_empty() {
            custom_card = custom_card.child(
                secondary("尚未导入自定义节点脚本。脚本需调用 defineNodePlugin({ id, name, description, needs: ['exit', 'services'], run(ctx) { ... } })。")
                    .py(px(8.)),
            );
        } else {
            for (idx, plugin) in custom.into_iter().enumerate() {
                if idx > 0 {
                    custom_card = custom_card.child(view().h(px(1.)).bg(border()));
                }
                custom_card = custom_card.child(node_plugin_row(s, plugin));
            }
        }

        view().gap(px(12.)).child(builtin_card).child(custom_card)
    });

    view().gap(px(12.)).child(header).child(list)
}

fn provider_card(s: State, provider: ProviderPlugin) -> View {
    let id_login = provider.id.clone();
    let id_refresh = provider.id.clone();
    let id_remove = provider.id.clone();
    let name = provider.name.clone();
    let name_del = provider.name.clone();
    let tone = match provider.status {
        ProviderStatus::Active => BadgeTone::Good,
        ProviderStatus::Pending => BadgeTone::Neutral,
        ProviderStatus::NeedsRelogin => BadgeTone::Warn,
    };
    let login_label = match provider.status {
        ProviderStatus::Pending => "浏览器登录",
        ProviderStatus::Active => "重新登录",
        ProviderStatus::NeedsRelogin => "重新登录",
    };

    let mut info = view().flex_1().min_w(px(0.)).gap(px(4.)).child(
        row()
            .gap(px(8.))
            .items_center()
            .child(label(name).font_weight(FontWeight::MEDIUM).truncate())
            .child(badge_view(provider.status.label().into(), tone)),
    );
    if !provider.description.is_empty() {
        info = info.child(secondary(provider.description.clone()).text_size(px(12.)));
    }
    if !provider.site.is_empty() {
        info = info.child(secondary(format!("官网：{}", provider.site)).text_size(px(11.5)));
    }
    if let Some(err) = &provider.last_error {
        info = info.child(
            label(format!("最近错误：{err}"))
                .text_size(px(11.5))
                .text_color(danger()),
        );
    }

    let mut btns = row().gap(px(8.)).items_center();
    if provider.status == ProviderStatus::Active {
        btns = btns.child(
            primary_button("更新订阅", move || {
                s.send(Action::Plugin(PluginAction::RefreshProvider(
                    id_refresh.clone(),
                )));
            })
            .disabled(move || s.busy.get()),
        );
    }
    btns = btns
        .child(
            button(login_label, move || {
                s.send(Action::Plugin(PluginAction::LoginProvider(
                    id_login.clone(),
                )));
            })
            .disabled(move || s.busy.get()),
        )
        .child(
            button("卸载", move || {
                s.confirm(
                    format!("卸载「{name_del}」"),
                    "将尝试解绑当前设备并移除关联的机场插件订阅与本地密钥。",
                    Action::Plugin(PluginAction::RemoveProvider(id_remove.clone())),
                );
            })
            .disabled(move || s.busy.get()),
        );

    card()
        .p(px(16.))
        .child(row().gap(px(12.)).items_center().child(info).child(btns))
}

fn provider_plugins_tab(s: State) -> View {
    let header = card().p(px(16.)).gap(px(10.)).child(
        row()
            .gap(px(12.))
            .items_center()
            .child(
                view()
                    .flex_1()
                    .gap(px(4.))
                    .child(heading("机场插件（cpx-plugin/2）"))
                    .child(secondary(
                        "导入服务商分发的 .cpx 描述文件，通过浏览器 OAuth 登录并由本机 Ed25519 设备密钥安全同步订阅。",
                    )),
            )
            .child(
                primary_button("导入 .cpx 插件", move || {
                    pick_file("选择机场插件 (.cpx)", "cpx", move |path| {
                        s.send(Action::Plugin(PluginAction::ImportProvider(path)));
                    });
                })
                .disabled(move || s.busy.get()),
            ),
    );

    let list = dynamic(move || {
        let providers = s.plugins.get().providers.clone();
        if providers.is_empty() {
            return card().p(px(20.)).child(
                secondary("尚未安装机场插件。点击右上角「导入 .cpx 插件」添加支持 cpx-plugin/2（deploy/gateway）的服务商。"),
            );
        }
        let mut box_view = view().gap(px(10.));
        for p in providers {
            box_view = box_view.child(provider_card(s, p));
        }
        box_view
    });

    view().gap(px(12.)).child(header).child(list)
}

pub(super) fn page(s: State) -> View {
    let tab = signal(0u8);
    let switcher = row()
        .gap(px(6.))
        .p(px(4.))
        .rounded(px(10.))
        .bg(inset())
        .child(
            control("节点插件", move || tab.set(0))
                .px(px(12.))
                .py(px(6.))
                .rounded(px(8.))
                .bg(move || if tab.get() == 0 { surface() } else { inset() })
                .child(
                    label("节点插件")
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || if tab.get() == 0 { ink() } else { muted() }),
                ),
        )
        .child(
            control("机场插件", move || tab.set(1))
                .px(px(12.))
                .py(px(6.))
                .rounded(px(8.))
                .bg(move || if tab.get() == 1 { surface() } else { inset() })
                .child(
                    label("机场插件")
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(move || if tab.get() == 1 { ink() } else { muted() }),
                ),
        );

    scrolled(
        view()
            .p(px(18.))
            .gap(px(14.))
            .child(row().child(switcher).child(spacer()))
            .child(dynamic(move || {
                if tab.get() == 0 {
                    node_plugins_tab(s)
                } else {
                    provider_plugins_tab(s)
                }
            })),
    )
}

pub(super) fn result_panel(s: State, result: Arc<NodePluginResult>) -> View {
    let copy_text = crate::engine::plugins::format_rows_text(&result);
    let rerun_id = result.plugin_id.clone();
    let rerun_proxy = result.proxy.clone();

    let actions = row()
        .gap(px(8.))
        .child(button("复制结果", move || {
            let text = copy_text.clone();
            spawn(async move {
                let _ = set_clipboard_text(text).await;
                s.notify("已复制探测结果");
            });
        }))
        .child(
            button("重新探测", move || {
                s.close();
                s.send(Action::Plugin(PluginAction::RunNodePlugin {
                    plugin_id: rerun_id.clone(),
                    proxy: rerun_proxy.clone(),
                }));
            })
            .disabled(move || s.busy.get()),
        );

    let body = if !result.services.is_empty() {
        let mut section = view().flex_1().min_h(px(0.)).gap(px(10.));
        if let Some(exit) = &result.exit {
            section = section.child(themes::node_exit_summary(exit));
        }
        section.child(themes::node_service_table(
            &result.services,
            result.exit.as_ref().map(|e| e.ip.as_str()),
        ))
    } else {
        let mut section = view().flex_1().min_h(px(0.)).gap(px(10.));
        if let Some(exit) = &result.exit {
            section = section.child(themes::node_exit_summary(exit));
        } else if !result.badges.is_empty() {
            let mut badges_row = row().gap(px(6.)).flex_wrap();
            for b in &result.badges {
                badges_row = badges_row.child(badge_view(b.label.clone(), b.tone));
            }
            section = section.child(badges_row);
        }
        let mut rows_view = view().gap(px(6.));
        for (k, v) in &result.rows {
            rows_view = rows_view.child(
                row()
                    .h(px(39.))
                    .px(px(10.))
                    .rounded(px(8.))
                    .hover(|v| v.bg(surface()))
                    .gap(px(12.))
                    .items_center()
                    .child(secondary(k.clone()).w(px(110.)).truncate())
                    .child(label(v.clone()).flex_1().min_w(px(0.)).truncate()),
            );
        }
        section.child(scrolled(rows_view))
    };

    forms::content(
        s,
        format!("{} · {}", result.title, result.proxy),
        actions,
        body,
    )
}
