use super::*;
use crate::config::aggregate::{self, Input, Source};
use anyhow::{Context, Result};

#[derive(Clone)]
enum Origin {
    Profile(String),
    Http {
        url: Signal<String>,
        minutes: Signal<String>,
    },
}

#[derive(Clone)]
struct Entry {
    name: Signal<String>,
    origin: Origin,
    filter: Signal<String>,
    exclude: Signal<String>,
    pattern: Signal<String>,
    replacement: Signal<String>,
    prefix: Signal<String>,
    suffix: Signal<String>,
}

impl Entry {
    fn new(source: Source) -> Self {
        Self {
            name: signal(source.name),
            origin: match source.input {
                Input::Profile { id } => Origin::Profile(id),
                Input::Http { url, minutes } => Origin::Http {
                    url: signal(url),
                    minutes: signal(minutes.to_string()),
                },
            },
            filter: signal(source.filter),
            exclude: signal(source.exclude_filter),
            pattern: signal(source.pattern),
            replacement: signal(source.replacement),
            prefix: signal(source.prefix),
            suffix: signal(source.suffix),
        }
    }

    fn read(&self) -> Result<Source> {
        let name = self.name.get_untracked().trim().to_owned();
        let input = match &self.origin {
            Origin::Profile(id) => Input::Profile { id: id.clone() },
            Origin::Http { url, minutes } => Input::Http {
                url: url.get_untracked().trim().to_owned(),
                minutes: minutes
                    .get_untracked()
                    .trim()
                    .parse()
                    .with_context(|| format!("请填写「{name}」的更新间隔"))?,
            },
        };
        Ok(Source {
            name,
            input,
            filter: self.filter.get_untracked(),
            exclude_filter: self.exclude.get_untracked(),
            pattern: self.pattern.get_untracked(),
            replacement: self.replacement.get_untracked(),
            prefix: self.prefix.get_untracked(),
            suffix: self.suffix.get_untracked(),
        })
    }

    fn fields(&self, catalog: &Catalog) -> View {
        let (name, prefix) = (self.name, self.prefix);
        let previous = std::cell::Cell::new(Source::default_prefix(&name.get_untracked()));
        effect(move || {
            let next = Source::default_prefix(&name.get());
            let old = previous.replace(next.clone());
            if old != next && prefix.get_untracked() == old {
                prefix.set(next);
            }
        });
        let title = field("来源名称", "在外部资源中显示", self.name, false).flex_1();
        let mut editor = card();
        match &self.origin {
            Origin::Http { url, minutes } => {
                editor = editor
                    .child(row().child(title).child(field("更新间隔（分钟）", "60", *minutes, false).w(px(185.))))
                    .child(field("集合地址", "https://…", *url, true))
                    .child(secondary("由 Mihomo 拉取，支持含 proxies 的 YAML、节点链接列表或 Base64。保存时不下载。"));
            }
            Origin::Profile(id) => {
                let label = catalog
                    .item(Kind::Profile, id)
                    .map(|v| string(v, "name"))
                    .unwrap_or("已删除");
                editor = editor.child(
                    row()
                        .child(title)
                        .child(secondary(format!("关联订阅 · {label}")).flex_1().truncate()),
                );
            }
        }
        editor
            .child(
                row()
                    .child(field("保留节点", "可选，例如 (?i)香港|HK", self.filter, false).flex_1())
                    .child(
                        field("排除节点", "可选，例如 到期|剩余流量", self.exclude, false).flex_1(),
                    ),
            )
            .child(
                row()
                    .child(field("改名表达式", "例如 ^HK-(.*)$", self.pattern, false).flex_1())
                    .child(
                        field(
                            "替换为",
                            "例如 香港 $1，留空删除匹配内容",
                            self.replacement,
                            false,
                        )
                        .flex_1(),
                    ),
            )
            .child(
                row()
                    .child(field("节点前缀", "可选，区分重名节点", self.prefix, false).flex_1())
                    .child(field("节点后缀", "可选", self.suffix, false).flex_1()),
            )
            .child(secondary(
                "先按原名用正则筛选，再执行改名，最后添加前后缀。留空的条件不生效。",
            ))
    }
}

#[derive(Clone, Copy)]
struct Editor {
    entries: Signal<Vec<Entry>>,
    current: Signal<usize>,
    owner: Owner,
}

impl Editor {
    fn add(self, name: &str, input: Input) {
        // Rows change owner when the source tab changes. Keep their fields
        // alive until the entire editor is closed.
        self.owner.run(|| {
            let name = self.entries.with_untracked(|rows| {
                let mut label = name.to_owned();
                let mut n = 1;
                while rows.iter().any(|row| row.name.get_untracked() == label) {
                    n += 1;
                    label = format!("{name} {n}");
                }
                label
            });
            let entry = Entry::new(Source::new(name, input));
            self.entries.update(|v| v.push(entry));
            self.current
                .set(self.entries.with_untracked(|v| v.len() - 1));
        })
    }

    fn shift(self, delta: isize) {
        let index = self.current.get_untracked();
        let next = index.saturating_add_signed(delta);
        if self
            .entries
            .with_untracked(|v| index < v.len() && next < v.len())
        {
            self.entries.update(|v| v.swap(index, next));
            self.current.set(next);
        }
    }

    fn remove(self) {
        let index = self.current.get_untracked();
        self.entries.update(|v| {
            if index < v.len() {
                v.remove(index);
            }
        });
        self.current.set(
            self.entries
                .with_untracked(|v| index.min(v.len().saturating_sub(1))),
        );
    }

    fn source_tabs(self, catalog: &Catalog) -> View {
        let entries = self.entries.get();
        let index = self.current.get();
        let Some(selected) = entries.get(index) else {
            return empty(
                "还没有来源",
                "选择已有订阅，或添加由 Mihomo 管理的远程地址。",
            );
        };
        let last = index + 1 == entries.len();
        let tabs = row()
            .flex_wrap()
            .children(entries.iter().enumerate().map(|(i, entry)| {
                let title = entry.name;
                control(format!("来源 {}", i + 1), move || self.current.set(i))
                    .bg(if i == index { tint() } else { surface() })
                    .px_3()
                    .py_2()
                    .max_w(px(220.))
                    .child(
                        label(move || format!("{} · {}", i + 1, title.get()))
                            .truncate()
                            .text_color(if i == index { accent() } else { ink() }),
                    )
            }));
        view()
            .gap_3()
            .child(tabs)
            .child(
                row()
                    .child(heading(format!("来源 {}", index + 1)))
                    .child(spacer())
                    .child(button("上移来源", move || self.shift(-1)).disabled(index == 0))
                    .child(button("下移来源", move || self.shift(1)).disabled(last))
                    .child(destructive("移除来源", move || self.remove())),
            )
            .child(selected.fields(catalog))
    }
}

pub(super) fn panel(s: State, id: Option<String>) -> View {
    let status = s.status.get_untracked().unwrap();
    let catalog = status.config;
    let (name, sources, original) = if let Some(id) = &id {
        let Ok(item) = catalog.item(Kind::Profile, id) else {
            return forms::content(s, "编辑聚合", view(), secondary("聚合已删除"));
        };
        let Ok(sources) = aggregate::sources(item) else {
            return forms::content(s, "编辑聚合", view(), secondary("聚合来源格式有误"));
        };
        (string(item, "name").to_owned(), sources, Some(item.clone()))
    } else {
        (String::new(), vec![], None)
    };
    let title = if id.is_some() {
        "编辑聚合"
    } else {
        "新建聚合"
    };
    let name = signal(name);
    let editor = Editor {
        entries: state::live(sources.into_iter().map(Entry::new).collect()),
        current: signal(0),
        owner: Owner::current(),
    };
    let choices = row().flex_wrap().children(
        catalog
            .items(Kind::Profile)
            .iter()
            .filter(|item| {
                !aggregate::is_aggregate(item)
                    && item["id"] != "default"
                    && !item["pluginId"].is_string()
            })
            .map(|item| {
                let key = string(item, "id").to_owned();
                let selected = key.clone();
                let label = string(item, "name").to_owned();
                button(format!("引用 {label}"), move || {
                    editor.add(&label, Input::Profile { id: key.clone() })
                })
                .disabled(move || {
                    editor.entries.with(|rows| {
                        rows.iter()
                            .any(|r| matches!(&r.origin, Origin::Profile(id) if id == &selected))
                    })
                })
            }),
    );
    let save = move || {
        let entries = editor
            .entries
            .with_untracked(|rows| rows.iter().map(Entry::read).collect::<Result<Vec<_>>>());
        match entries {
            Ok(sources) => s.change(Change::Aggregate {
                original: original.clone(),
                name: name.get_untracked(),
                sources,
            }),
            Err(e) => s.error(e.to_string()),
        }
    };
    forms::content(s, title, primary_button("保存聚合", save).disabled(move || s.busy.get()),
        scrolled(stack()
            .child(card()
                .child(row().child(field("聚合名称", "例如 日常线路", name, false).flex_1())
                    .child(button("添加远程来源", move || editor.add("远程", Input::Http { url: String::new(), minutes: 60 }))))
                .child(choices)
                .child(secondary("引用已有订阅的 proxies 节点，随原订阅更新。聚合使用独立的「节点选择」代理组和规则，不合并原订阅的分组与分流规则。")))
            .child(dynamic(move || editor.source_tabs(&catalog)))
        )
    )
}
