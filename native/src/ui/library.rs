use super::*;
use crate::{config::aggregate::is_aggregate, storage};
use nsh_core::file_dialog::{OpenDialog, SaveDialog};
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

pub(super) fn backup(s: State) {
    spawn(async move {
        let filename = chrono::Local::now()
            .format("Clash-Party-%Y-%m-%d-%H%M%S.zip")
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
    s.confirm("导入 Clash Party 配置",format!("将导入选定的订阅、覆写和规则。仅导入已保存的 Mihomo 配置，旧版内置服务的订阅将保留为本地快照。替换前会自动备份。不会改动源文件。请确认信任其中的 JavaScript 脚本。\n\n{}",path.display()),Action::Import(path));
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

fn entry(s: State, c: &Catalog, item: &Value, kind: Kind) -> View {
    let id = string(item, "id").to_owned();
    let name = string(item, "name").to_owned();
    let active = kind == Kind::Profile && c.current() == id;
    let aggregate = kind == Kind::Profile && is_aggregate(item);
    let doc = if kind == Kind::Profile {
        Document::Profile(id.clone())
    } else {
        Document::Override(id.clone())
    };
    let mut top = row()
        .flex_wrap()
        .child(heading(name.clone()).flex_1().truncate())
        .child(when(
            move || active,
            || {
                secondary("使用中")
                    .text_color(good())
                    .font_weight(FontWeight::BOLD)
            },
        ));
    if item["type"] == "remote" {
        let key = id.clone();
        if !item["pluginId"].is_string() {
            let source = id.clone();
            top = top.child(button("订阅设置", move || {
                s.panel.set(Some(Panel::Source(kind, source.clone())))
            }));
            top = top.child(button("更新", move || {
                s.send(Action::RefreshItem(kind, key.clone()))
            }));
        } else {
            top = top.child(secondary("插件订阅 · 请在旧版更新"));
        }
    }
    if kind == Kind::Profile && !active {
        let key = id.clone();
        top = top.child(button("使用", move || {
            s.change(Change::SelectProfile(key.clone()))
        }));
    }
    if kind == Kind::Override {
        let global = item["global"] == true;
        let key = id.clone();
        top = top.child(secondary("全局")).child(toggle(
            "全局覆写",
            move || global,
            move || s.change(Change::Global(key.clone(), !global)),
        ));
        if let Ok(profile) = c.item(Kind::Profile, c.current()) {
            let key = id.clone();
            let pid = c.current().to_owned();
            let attached = array(profile, "override").iter().any(|v| v == &id);
            top = top.child(button(
                if attached {
                    "取消关联"
                } else {
                    "关联当前订阅"
                },
                move || {
                    s.change(Change::Attach {
                        id: key.clone(),
                        profile: pid.clone(),
                        enabled: !attached,
                    })
                },
            ));
        }
    }
    let up = id.clone();
    let down = id.clone();
    let rename = id.clone();
    let title = name.clone();
    let edit = if aggregate {
        let key = id.clone();
        button("编辑聚合", move || {
            s.panel.set(Some(Panel::Aggregate(Some(key.clone()))))
        })
    } else {
        button("编辑", move || s.send(Action::Read(doc.clone())))
    };
    let mut actions = row()
        .flex_wrap()
        .child(edit)
        .child(button("重命名", move || {
            s.name.set(title.clone());
            s.panel.set(Some(Panel::Rename(kind, rename.clone())));
        }));
    if kind == Kind::Profile {
        let key = id.clone();
        if item["type"] == "local" && !item["pluginId"].is_string() {
            let pid = id.clone();
            actions = actions.child(button("节点与规则", move || {
                s.send(Action::BrowseLocal(
                    pid.clone(),
                    crate::config::local::Section::Nodes,
                ))
            }));
        }
        actions = actions.child(button("规则覆写", move || {
            s.send(Action::Read(Document::Rules(key.clone())))
        }));
    }
    actions = actions
        .child(button("上移", move || {
            s.change(Change::Move(kind, up.clone(), -1))
        }))
        .child(button("下移", move || {
            s.change(Change::Move(kind, down.clone(), 1))
        }))
        .child(spacer())
        .child(destructive("删除", move || {
            s.confirm(
                format!("删除「{name}」"),
                if aggregate {
                    "将删除聚合设置和对应的规则覆写，保留原订阅。"
                } else {
                    "将删除本地配置文件和关联关系。"
                },
                Action::Change(Change::Remove(kind, id.clone())),
            )
        }));
    card()
        .border_color(if active { accent() } else { border() })
        .child(top)
        .child(secondary(metadata(item, kind)))
        .child(actions)
}

pub(super) fn library(s: State, kind: Kind) -> View {
    let profiles = kind == Kind::Profile;
    let mut toolbar = row().flex_wrap().child(primary_button(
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
            .child(button("从旧版导入", move || {
                if let Ok(path) = storage::legacy_dir()
                    && path.join("profile.yaml").is_file()
                {
                    import(s, path)
                } else {
                    pick(s, "选择旧版数据目录", true, move |p| import(s, p))
                }
            }))
            .child(button("导入备份", move || {
                pick(s, "选择 ZIP 备份", false, move |p| import(s, p))
            }))
            .child(button("导出备份", move || backup(s)));
    } else {
        toolbar = toolbar.child(button("添加 WireGuard", move || s.wg()).test_id("add-wg"));
    }
    toolbar = toolbar.child(spacer()).child(button("运行配置", move || {
        s.send(Action::Read(Document::Runtime))
    }));
    view().flex_1().gap_3().child(toolbar)
        .child(when(move||!profiles,move||secondary(move||s.config().map_or_else(String::new,|c|{
            let current=c.item(Kind::Profile,c.current()).map(|p|string(p,"name")).unwrap_or("未选择");
            format!("当前订阅   {current}     ·     全局覆写先执行，随后按关联顺序执行订阅覆写。")
        }))))
        .child(view().flex_1().child(dynamic(move||{
            let c=s.config().unwrap();
            let items=c.items(kind);
            if items.is_empty(){
                return empty(if profiles{"还没有订阅"}else{"还没有覆写"},if profiles{"添加远程订阅、本地 YAML，或导入旧版配置。"}else{"添加 YAML、JavaScript 或 WireGuard 配置。"})
            }
            scrolled(stack().children(items.iter().map(|item|entry(s,&c,item,kind))))
        })))
}
