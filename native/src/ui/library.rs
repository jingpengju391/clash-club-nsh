mod preview;
use super::*;
use crate::{config::aggregate::is_aggregate, storage};
use nsh_core::file_dialog::{OpenDialog, SaveDialog};
pub(super) use preview::Preview;
use std::path::PathBuf;

pub(super) fn pick(
    s: State,
    title: &'static str,
    folder: bool,
    done: impl FnOnce(PathBuf) + 'static,
) {
    let dialog = if folder {
        OpenDialog::folders()
    } else {
        OpenDialog::files()
    };
    spawn(async move {
        match pick_paths(dialog.title(title)).await {
            Ok(Some(paths)) => {
                if let Some(path) = paths.into_iter().next() {
                    done(path)
                }
            }
            Ok(None) => {}
            Err(e) => s.error(e),
        }
    });
}

pub(super) fn save_as(s: State, name: &'static str, done: impl FnOnce(PathBuf) + 'static) {
    spawn(async move {
        match pick_save_path(SaveDialog::new().title("另存为新文件").file_name(name)).await {
            Ok(Some(p)) => done(p),
            Ok(None) => {}
            Err(e) => s.error(e),
        }
    });
}

pub(super) fn backup(s: State) {
    spawn(async move {
        let filename = chrono::Local::now()
            .format("Clash-Club-%Y-%m-%d-%H%M%S.zip")
            .to_string();
        match pick_save_path(SaveDialog::new().title("保存配置备份").file_name(filename)).await
        {
            Ok(Some(p)) => s.send(Action::Backup(p)),
            Ok(None) => {}
            Err(e) => s.error(e),
        }
    });
}

pub(super) fn import(s: State, path: PathBuf) {
    s.confirm("导入备份或旧版配置",format!("将导入选定的订阅、覆写和规则。仅导入已保存的 YAML 配置，旧版内置服务的订阅将保留为本地快照。替换前会自动备份。不会改动源文件。请确认信任其中的 JavaScript 脚本。\n\n{}",path.display()),Action::Import(path));
}

fn metadata(item: &Value, kind: Kind) -> String {
    let mut parts = vec![];
    parts.push(if is_aggregate(item) {
        format!("聚合 · {} 个来源", array(item, "sources").len())
    } else if item["type"] == "remote" {
        "远程".to_owned()
    } else {
        "本地".to_owned()
    });
    if kind == Kind::Override {
        parts.push(
            if item["ext"] == "js" {
                "JavaScript"
            } else {
                "YAML"
            }
            .into(),
        )
    } else if !array(item, "override").is_empty() {
        parts.push(format!("{} 项覆写", array(item, "override").len()));
    }
    if let Some(t) = item["updated"]
        .as_i64()
        .and_then(chrono::DateTime::from_timestamp_millis)
    {
        parts.push(
            t.with_timezone(&chrono::Local)
                .format("%m-%d %H:%M 更新")
                .to_string(),
        );
    }
    if let Some(note) = item["linkImport"].as_str() {
        parts.push(note.to_owned());
    }
    let extra = &item["extra"];
    if let Some(total) = extra["total"].as_u64().filter(|n| *n > 0) {
        let used = extra["upload"]
            .as_u64()
            .unwrap_or_default()
            .saturating_add(extra["download"].as_u64().unwrap_or_default());
        parts.push(format!("已用 {} / {}", bytes(used), bytes(total)));
    }
    if let Some(t) = extra["expire"]
        .as_i64()
        .filter(|n| *n > 0)
        .and_then(|sec| chrono::DateTime::from_timestamp(sec, 0))
    {
        parts.push(
            t.with_timezone(&chrono::Local)
                .format("%Y-%m-%d 到期")
                .to_string(),
        );
    }
    parts.join("    ·    ")
}

pub(super) fn migrate(s: State) {
    if let Ok(path) = storage::legacy_dir()
        && path.join("profile.yaml").is_file()
    {
        import(s, path)
    } else {
        pick(s, "选择旧版数据目录", true, move |path| {
            import(s, path)
        })
    }
}

pub(super) fn restore(s: State) {
    pick(s, "选择 ZIP 备份", false, move |path| import(s, path))
}

pub(super) fn updatable(item: &Value) -> bool {
    item["type"] == "remote" && !item["pluginId"].is_string()
}

fn more_actions(s: State, kind: Kind, item: &Value, position: usize, c: &Catalog) -> View {
    let id = string(item, "id").to_owned();
    let name = string(item, "name").to_owned();
    let title = name.clone();
    let key = id.clone();
    let mut actions = row()
        .gap(px(7.))
        .flex_wrap()
        .child(button("重命名", move || {
            s.name.set(title.clone());
            s.panel.set(Some(Panel::Rename(kind, key.clone())));
        }));
    if updatable(item) {
        let key = id.clone();
        actions = actions.child(button("订阅设置", move || {
            s.panel.set(Some(Panel::Source(kind, key.clone())))
        }));
    }
    if kind == Kind::Profile {
        let key = id.clone();
        let profile = id.clone();
        actions = actions.child(button("内核解析", move || {
            s.send(Action::Profile(crate::engine::profiles::Request::Inspect(
                profile.clone(),
            )))
        }));
        for (links, title, name) in [
            (true, "导出分享链接", "nodes.txt"),
            (false, "导出展开的 YAML", "profile.yaml"),
        ] {
            let profile = id.clone();
            actions=actions.child(button(title,move||{
                let id=profile.clone();
                save_as(s,name,move|path|{
                    s.confirm(title,if links {"将使用明文保存节点链接和凭据。仅导出内核支持分享格式的静态节点，请妥善保管。"}else{"将明文保存订阅及密钥，展开 YAML 引用。副本不包含应用覆写和 DNS 保护，请勿直接分享。"},Action::Profile(crate::engine::profiles::Request::Export{id,path,links}));
                });
            }));
        }
        actions = actions.child(button("规则覆写", move || {
            s.send(Action::RuleOverrides {
                profile: key.clone(),
                global: false,
            })
        }));
    }
    let len = c.items(kind).len();
    if len > 1 {
        for (delta, label, at_end) in [
            (-1, "上移", position == 0),
            (1, "下移", position + 1 == len),
        ] {
            let key = id.clone();
            actions = actions.child(
                button(label, move || {
                    s.change(Change::Move(kind, key.clone(), delta))
                })
                .disabled(move || {
                    at_end || s.busy.get() || !s.filter.with(|q| q.trim().is_empty())
                }),
            );
        }
    }
    let active = kind == Kind::Profile && id == c.current();
    let replacement = c
        .items(kind)
        .iter()
        .find(|v| v["id"] != id)
        .map(|v| string(v, "name").to_owned());
    actions.child(spacer()).child(
        destructive("删除", move || {
            let action = Action::Change(Change::Remove(kind, id.clone()));
            if active && s.running() {
                if let Some(next) = &replacement {
                    s.confirm(
                        format!("删除「{name}」"),
                        format!(
                            "内核正在使用这份订阅。删除后会立即改用「{next}」，现有连接可能中断。"
                        ),
                        action,
                    );
                } else {
                    s.error("这是正在使用的唯一订阅，请先停止内核。".into());
                }
            } else {
                s.send(action)
            }
        })
        .disabled(move || s.busy.get()),
    )
}

fn bind_rules(s: State, profile: String, id: String) {
    if let Some(revision) = s
        .status
        .with_untracked(|status| status.as_ref().map(|st| st.revision))
    {
        s.change(Change::RuleOverrides {
            revision,
            profile,
            global: None,
            local: None,
            binding: Some(id),
            override_text: None,
        });
    }
}

fn entry(
    s: State,
    c: &Catalog,
    kind: Kind,
    position: usize,
    expanded: Signal<String>,
    managed: &str,
) -> View {
    let item = &c.items(kind)[position];
    let id = string(item, "id").to_owned();
    let name = string(item, "name").to_owned();
    let active = kind == Kind::Profile && c.current() == id;
    let aggregate = kind == Kind::Profile && is_aggregate(item);
    let key = id.clone();
    let switching = computed(move || {
        s.feedback.find(|i| match i {
            feedback::Intent::Profile(v) if kind == Kind::Profile => Some(*v == key),
            _ => None,
        })
    });
    let selected = move || switching.get().unwrap_or(active);
    let mut actions = row().gap(px(7.)).flex_wrap();
    if kind == Kind::Profile && !active {
        let key = id.clone();
        actions = actions.child(
            button("使用", move || {
                s.change(Change::SelectProfile(key.clone()))
            })
            .disabled(move || switching.get().is_some())
            .accessibility_description(format!("切换到「{name}」")),
        );
    }
    if item["type"] == "remote" {
        if !item["pluginId"].is_string() {
            let key = id.clone();
            let status = id.clone();
            actions = actions.child(dynamic(move || {
                let waiting = s.feedback.updating(kind, &status);
                let key = key.clone();
                button(if waiting { "更新中…" } else { "更新" }, move || {
                    s.send(Action::RefreshItem(kind, key.clone()))
                })
                .disabled(waiting)
            }));
        } else {
            actions = actions.child(secondary("请在旧版更新此订阅"));
        }
    }
    let mut bound_editor = None;
    if kind == Kind::Override {
        use crate::config::OverrideScope;
        let profile = c.item(Kind::Profile, managed).ok();
        let global = item["global"] == true;
        let attached = profile.is_some_and(|p| array(p, "override").iter().any(|v| v == &id));
        if item["ruleOnly"] != true {
            let scope = if global {
                OverrideScope::Global
            } else if attached {
                OverrideScope::Subscription
            } else {
                OverrideScope::None
            };
            let mut scopes = row().gap(px(3.)).flex_wrap();
            for (value, title) in [
                (OverrideScope::None, "未应用"),
                (
                    OverrideScope::Subscription,
                    if managed == c.current() {
                        "当前订阅"
                    } else {
                        "所选订阅"
                    },
                ),
                (OverrideScope::Global, "全局"),
            ] {
                let key = id.clone();
                let pid = managed.to_owned();
                scopes = scopes.child(
                    chip(
                        title,
                        move || scope == value,
                        move || {
                            if scope != value {
                                s.change(Change::OverrideScope {
                                    id: key.clone(),
                                    profile: pid.clone(),
                                    scope: value,
                                });
                            }
                        },
                    )
                    .disabled(profile.is_none() && value == OverrideScope::Subscription),
                );
            }
            let effective = global
                || c.item(Kind::Profile, c.current())
                    .is_ok_and(|p| array(p, "override").iter().any(|v| v == &id));
            actions =
                actions.child(secondary("配置覆写")).child(scopes).child(
                    secondary(if effective { "已生效" } else { "未应用" })
                        .text_color(if effective { good() } else { muted() }),
                );
        }
        let bindings: Vec<_> = c
            .items(Kind::Profile)
            .iter()
            .filter(|p| p["ruleOverride"] == id)
            .collect();
        if !bindings.is_empty() || item["hasRules"] == true {
            let names = bindings
                .iter()
                .map(|p| string(p, "name"))
                .collect::<Vec<_>>()
                .join("、");
            let effective = bindings.iter().any(|p| p["id"] == c.current());
            actions = actions
                .child(secondary("规则绑定"))
                .child(label(if names.is_empty() {
                    "未绑定".into()
                } else {
                    names
                }))
                .child(
                    secondary(if effective { "已生效" } else { "未应用" })
                        .text_color(if effective { good() } else { muted() }),
                );
        }
        if let Some(profile) = profile
            .filter(|p| p["ruleOverride"] == id)
            .or_else(|| bindings.first().copied())
        {
            bound_editor = Some(string(profile, "id").to_owned());
        }
        if profile.is_some_and(|p| p["ruleOverride"] != id)
            && crate::config::rule_edits::bindable(item)
        {
            let pid = managed.to_owned();
            let key = id.clone();
            actions = actions.child(button("绑定订阅规则", move || {
                bind_rules(s, pid.clone(), key.clone())
            }));
        }
        if item["hasRules"] == true || bound_editor.is_some() {
            let key = id.clone();
            actions = actions.child(button("导出", move || {
                let key = key.clone();
                save_as(s, "override.yaml", move |path| {
                    s.send(Action::ExportOverride(key, path))
                });
            }));
        }
    }
    let key = id.clone();
    actions = actions.child(if aggregate {
        button("编辑聚合", move || {
            s.panel.set(Some(Panel::Aggregate(Some(key.clone()))))
        })
    } else if let Some(profile) = bound_editor {
        button("编辑规则", move || {
            s.send(Action::RuleOverrides {
                profile: profile.clone(),
                global: false,
            })
        })
    } else {
        let doc = if kind == Kind::Profile {
            Document::Profile(key)
        } else {
            Document::Override(key)
        };
        button("编辑", move || s.send(Action::Read(doc.clone())))
    });
    if kind == Kind::Profile && item["type"] == "local" && !item["pluginId"].is_string() {
        let key = id.clone();
        actions = actions.child(button("节点与规则", move || {
            s.send(Action::BrowseLocal(
                key.clone(),
                crate::config::local::Section::Nodes,
            ))
        }));
    }
    let key = id.clone();
    let open = computed(move || expanded.with(|v| v == &key));
    let more_id = id.clone();
    let more = disclosure(
        "更多",
        move || open.get(),
        move || {
            expanded.set(if open.get_untracked() {
                String::new()
            } else {
                more_id.clone()
            })
        },
    )
    .label(format!("更多操作 {name}"));
    let details = metadata(item, kind);
    let title = row()
        .min_w(px(0.))
        .gap(px(8.))
        .child(heading(name).truncate().min_w(px(0.)))
        .child(when(selected, move || {
            row()
                .transition_colors()
                .duration(transitions::RESPONSE)
                .gap(px(6.))
                .rounded(px(6.))
                .px(px(7.))
                .py(px(3.))
                .flex_shrink_0()
                .bg(move || {
                    if switching.get() == Some(true) {
                        tint()
                    } else {
                        ok_bg()
                    }
                })
                .child(dot(move || {
                    if switching.get() == Some(true) {
                        accent()
                    } else {
                        good()
                    }
                }))
                .child(
                    secondary(move || {
                        if switching.get() == Some(true) {
                            "切换中…"
                        } else {
                            "使用中"
                        }
                    })
                    .text_color(move || {
                        if switching.get() == Some(true) {
                            accent()
                        } else {
                            good()
                        }
                    })
                    .text_size(px(11.)),
                )
        }));
    let glyph = if aggregate {
        "M4 5h7v5H4zM13 14h7v5h-7zM7 10v6h6M16 14V7h-5"
    } else if kind == Kind::Override {
        Page::Overrides.path()
    } else if item["type"] == "remote" {
        "M6 18a4.5 4.5 0 0 1-.6-9A6.5 6.5 0 0 1 18 8a5 5 0 1 1 .8 10H6Z"
    } else {
        Page::Profiles.path()
    };
    let more_key = id.clone();
    let target = id.clone();
    let highlight = id.clone();
    let info = if kind == Kind::Profile {
        control(
            format!("预览订阅 {}", string(item, "name")),
            move || s.preview.id.set(target.clone()),
        )
        .hover(|h| h.bg(inset()))
    } else {
        view()
    };
    card()
        .key(id)
        .transition_colors()
        .duration(transitions::RESPONSE)
        .p(px(15.))
        .gap(px(13.))
        .border_color(move || {
            if kind == Kind::Profile && s.preview.id.with(|v| v == &highlight) {
                selected_edge()
            } else {
                border()
            }
        })
        .child(
            row()
                .gap(px(12.))
                .child(
                    info.flex_1()
                        .min_w(px(0.))
                        .flex_row()
                        .items_center()
                        .gap(px(10.))
                        .child(emblem(glyph, active))
                        .child(
                            view()
                                .min_w(px(0.))
                                .flex_1()
                                .gap(px(5.))
                                .child(title)
                                .child(secondary(details)),
                        ),
                )
                .child(more),
        )
        .child(actions.pl(px(50.)))
        .child(when(
            move || open.get(),
            move || {
                let Some(c) = s.config() else { return view() };
                let Some((pos, item)) = c
                    .items(kind)
                    .iter()
                    .enumerate()
                    .find(|(_, v)| v["id"] == more_key)
                else {
                    return view();
                };
                more_actions(s, kind, item, pos, &c)
                    .pt(px(11.))
                    .border_t_1()
                    .border_color(border())
            },
        ))
}

pub(super) fn library(s: State, kind: Kind) -> View {
    let profiles = kind == Kind::Profile;
    let expanded = signal(String::new());
    let backups = signal(false);
    let selection = signal(String::new());
    let managed = computed(move || {
        let Some(c) = s.config() else {
            return String::new();
        };
        let id = selection.get();
        if c.item(Kind::Profile, &id).is_ok() {
            id
        } else {
            c.current().to_owned()
        }
    });
    let mut toolbar = row().gap(px(7.)).child(primary_button(
        if profiles {
            "添加订阅"
        } else {
            "添加覆写"
        },
        move || s.add(kind),
    ));
    if profiles {
        toolbar = toolbar
            .child(button("新建聚合", move || {
                s.panel.set(Some(Panel::Aggregate(None)))
            }))
            .child(disclosure(
                "导入与备份",
                move || backups.get(),
                move || backups.update(|v| *v = !*v),
            ));
    } else {
        toolbar = toolbar.child(button("添加 WireGuard", move || s.wg()).test_id("add-wg"));
    }
    let what = if profiles { "订阅" } else { "覆写" };
    let entries = view()
        .flex_1()
        .min_h(px(0.))
        .child(scroll().fade_edges().flex_1().child(dynamic(move || {
            let c = s.config().unwrap();
            let items = c.items(kind);
            let profile = managed.get();
            if items.is_empty() {
                return empty(
                    if profiles {
                        "还没有订阅"
                    } else {
                        "还没有文件覆写"
                    },
                    if profiles {
                        "添加远程地址、本地 YAML，或导入已有配置。"
                    } else {
                        "使用 YAML、JavaScript 或 WireGuard 调整订阅配置。"
                    },
                );
            }
            let q = s.filter.get().trim().to_lowercase();
            let rows: Vec<_> = items
                .iter()
                .enumerate()
                .filter(|(_, item)| activity::matches_filter(&q, string(item, "name")))
                .map(|(i, _)| entry(s, &c, kind, i, expanded, &profile))
                .collect();
            if rows.is_empty() {
                return activity::clear_filter(s, what);
            }
            stack().gap(px(10.)).children(rows)
        })));
    view()
        .flex_1()
        .min_h(px(0.))
        .gap_3()
        .child(if profiles {
            settings::check_report(s)
        } else {
            let choices = move || {
                s.config().map_or_else(Vec::new, |c| {
                    c.items(Kind::Profile)
                        .iter()
                        .map(|p| {
                            nsh_base::SelectItem::new(
                                string(p, "id").to_owned(),
                                string(p, "name").to_owned(),
                            )
                        })
                        .collect()
                })
            };
            let open = move |global| {
                s.send(Action::RuleOverrides {
                    profile: managed.get(),
                    global,
                })
            };
            // The theme can replace the first frame before NSH mounts the
            // select. Bind it only once its host has survived layout.
            let mounted = signal(false);
            row()
                .child(secondary("管理订阅"))
                .child(
                    view()
                        .h(px(38.))
                        .flex_1()
                        .min_w(px(0.))
                        .on_layout(move |_: &Bounds<Points>| mounted.set(true))
                        .child(when(
                            move || mounted.get(),
                            move || {
                                rule_edits::picker(
                                    "管理订阅",
                                    choices,
                                    move || managed.get(),
                                    move |v| selection.set(v),
                                )
                            },
                        )),
                )
                .child(button("全局规则", move || open(true)))
                .child(button("订阅规则", move || open(false)))
        })
        .child(when(
            move || {
                !profiles
                    && s.config()
                        .is_some_and(|c| c.item(Kind::Profile, &managed.get()).is_ok())
            },
            move || {
                dynamic(move || {
                    let profile = managed.get();
                    let Some(c) = s.config() else {
                        return view();
                    };
                    let bound = crate::config::rule_edits::binding(&c, &profile);
                    let mut line = row()
                        .gap_2()
                        .flex_wrap()
                        .child(secondary("订阅规则保存位置"));
                    if bound.is_empty() {
                        line = line.child(secondary("添加规则时自动创建覆写"));
                    } else if let Ok(item) = c.item(Kind::Override, &bound) {
                        line = line.child(label(string(item, "name").to_owned()));
                    }
                    line
                })
            },
        ))
        .child(toolbar.child(activity::search(
            s,
            if profiles {
                "搜索订阅名称"
            } else {
                "搜索覆写名称"
            },
            false,
        )))
        .child(when(
            move || profiles && backups.get(),
            move || {
                card()
                    .p(px(11.))
                    .gap_2()
                    .child(
                        row()
                            .flex_wrap()
                            .child(
                                button("从旧版导入", move || migrate(s))
                                    .disabled(move || s.running()),
                            )
                            .child(
                                button("导入备份", move || restore(s))
                                    .disabled(move || s.running()),
                            )
                            .child(button("导出备份", move || backup(s))),
                    )
                    .child(secondary(move || {
                        if s.running() {
                            "导入前请先停止内核。运行期间仍可导出备份。"
                        } else {
                            "导入会替换当前配置，替换前会自动备份。"
                        }
                    }))
            },
        ))
        .child(
            row()
                .child(
                    secondary(move || {
                        s.config().map_or_else(String::new, |c| {
                            if profiles {
                                let count = c.items(kind).len();
                                format!("共 {count} 份订阅")
                            } else {
                                "先执行全局和订阅文件覆写，再应用全局规则和订阅规则。".to_owned()
                            }
                        })
                    })
                    .flex_1()
                    .truncate(),
                )
                .child(when(
                    move || s.config().is_some_and(|c| c.has_profile()),
                    move || {
                        button(
                            if profiles {
                                "运行配置"
                            } else {
                                "当前运行配置"
                            },
                            move || s.send(Action::Read(Document::Runtime)),
                        )
                    },
                )),
        )
        .child(if profiles {
            row()
                .flex_1()
                .min_h(px(0.))
                .gap_3()
                .items_stretch()
                .child(entries.min_w(px(0.)))
                .child(preview::panel(s))
        } else {
            entries
        })
}
