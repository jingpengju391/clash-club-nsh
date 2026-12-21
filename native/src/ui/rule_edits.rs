use super::*;
use crate::config::{
    local::{BUILTIN_OUTBOUNDS, Form},
    rule_edits::{Book, Origin, Row, Sheet, document, empty_edits, full_document, rules_from_full},
};
use anyhow::{Result, ensure};
use nsh_base::{SelectEntry, SelectItem};
use std::sync::Arc;

const TYPES: &[&str] = &[
    "DOMAIN",
    "DOMAIN-SUFFIX",
    "DOMAIN-KEYWORD",
    "DOMAIN-REGEX",
    "DOMAIN-WILDCARD",
    "GEOSITE",
    "GEOIP",
    "SRC-GEOIP",
    "IP-ASN",
    "SRC-IP-ASN",
    "IP-CIDR",
    "IP-CIDR6",
    "SRC-IP-CIDR",
    "IP-SUFFIX",
    "SRC-IP-SUFFIX",
    "SRC-PORT",
    "DST-PORT",
    "IN-PORT",
    "DSCP",
    "PROCESS-NAME",
    "PROCESS-PATH",
    "PROCESS-NAME-WILDCARD",
    "PROCESS-PATH-WILDCARD",
    "PROCESS-NAME-REGEX",
    "PROCESS-PATH-REGEX",
    "UID",
    "NETWORK",
    "IN-TYPE",
    "IN-NAME",
    "IN-USER",
    "RULE-SET",
    "AND",
    "OR",
    "NOT",
    "MATCH",
];

pub(super) fn picker(
    title: &'static str,
    choices: impl Fn() -> Vec<SelectItem> + 'static,
    chosen: impl Fn() -> String + Copy + 'static,
    change: impl Fn(String) + 'static,
) -> View {
    let items = computed(choices);
    let trigger = row()
        .bg(style::canvas())
        .border_1()
        .border_color(outline())
        .rounded(px(8.))
        .h(px(38.))
        .px(px(10.))
        .hover(|h| h.bg(hover()))
        .focus_within(|s| s.border_color(accent()))
        .child(
            label(move || {
                let id = chosen();
                items.with(|v| {
                    v.iter()
                        .find(|i| i.value.as_str() == id)
                        .map_or_else(|| "未选择".into(), |i| i.title.clone())
                })
            })
            .flex_1()
            .truncate(),
        )
        .child(icon("M6 9l6 6 6-6", 15., muted()));
    view().child(
        nsh_base::select()
            .items(move || items.get())
            .disabled(move || items.with(Vec::is_empty))
            .value(move || Some(SharedString::from(chosen())))
            .searchable(true)
            .cover(false)
            .search_placeholder("搜索…")
            .search_accessibility_label(format!("搜索{title}"))
            .accessibility_label(title)
            .trigger(trigger)
            .popup_class("bg-popover border border-border rounded-lg p-1 max-h-[320px]")
            .search_class("h-[34px] px-2 text-[13px] text-foreground")
            .item_class(
                "h-[34px] justify-center rounded-md px-2 focus:bg-accent hover:bg-secondary",
            )
            .empty(secondary("没有匹配项"))
            .render_item(|e: &SelectEntry| label(e.title.clone()).truncate())
            .on_change(move |v: &Option<SharedString>| {
                if let Some(v) = v {
                    change(v.to_string());
                }
            }),
    )
}

fn validated_rule(form: &Form) -> Result<String> {
    let raw = form.rule()?;
    ensure!(
        matches!(
            form.kind.as_str(),
            "AND"
                | "SUB-RULE"
                | "OR"
                | "NOT"
                | "DOMAIN-REGEX"
                | "PROCESS-NAME-REGEX"
                | "PROCESS-PATH-REGEX"
        ) || !form.pattern.contains(','),
        "匹配内容不能含逗号"
    );
    if matches!(form.kind.as_str(), "IP-CIDR" | "IP-CIDR6" | "SRC-IP-CIDR") {
        let net = form.pattern.trim().parse::<ipnet::IpNet>();
        ensure!(
            net.is_ok_and(|net| form.kind != "IP-CIDR6" || net.addr().is_ipv6()),
            "请填写有效的 CIDR 网段"
        );
    }
    Ok(raw)
}

fn proxy_target(book: Stored<Arc<Book>>, category: Signal<String>, target: Signal<String>) -> View {
    view()
        .gap_2()
        .child(view().gap_1().child(secondary("代理目标")).child(picker(
            "代理目标",
            || {
                BUILTIN_OUTBOUNDS
                    .iter()
                    .map(|name| SelectItem::new(*name, *name))
                    .chain([
                        SelectItem::new("nodes", "节点"),
                        SelectItem::new("groups", "代理组"),
                    ])
                    .collect()
            },
            move || category.get(),
            move |v| {
                if v != category.get_untracked() {
                    target.set(if matches!(v.as_str(), "nodes" | "groups") {
                        String::new()
                    } else {
                        v.clone()
                    });
                    category.set(v);
                }
            },
        )))
        .child(dynamic(move || {
            let (title, nodes) = match category.get().as_str() {
                "nodes" => ("代理节点", true),
                "groups" => ("代理组", false),
                _ => return view(),
            };
            view().gap_1().child(secondary(title)).child(picker(
                title,
                move || {
                    let book = book.get();
                    let names = if nodes { &book.nodes } else { &book.groups };
                    names
                        .iter()
                        .map(|name| SelectItem::new(name.clone(), name.clone()))
                        .collect()
                },
                move || target.get(),
                move |v| target.set(v),
            ))
        }))
}

pub(super) fn connection_panel(
    s: State,
    book: Arc<Book>,
    detail: Arc<activity::ConnectionDetail>,
) -> View {
    let Some((initial_kind, initial_pattern)) = detail.presets.first() else {
        return forms::content(
            s,
            "添加前置规则",
            view(),
            secondary("当前连接没有可用的匹配信息"),
        );
    };
    let kind = signal((*initial_kind).to_owned());
    let pattern = signal(initial_pattern.clone());
    let global = signal(false);
    let category = signal("DIRECT".to_owned());
    let target = signal("DIRECT".to_owned());
    let book = stored(book);
    let detail = stored(detail);
    let save = move || {
        let result = (|| -> Result<Change> {
            let book = book.get();
            let global = global.get_untracked();
            let raw = validated_rule(&Form {
                kind: kind.get_untracked(),
                pattern: pattern.get_untracked(),
                target: target.get_untracked(),
                ..Form::default()
            })?;
            let text = book
                .preview(&book.global, (!global).then_some(&book.local))?
                .add(&raw, false)?;
            Ok(Change::RuleOverrides {
                revision: book.revision,
                profile: book.profile.clone(),
                global: global.then(|| text.clone()),
                local: (!global).then_some(text),
                binding: None,
                override_text: None,
            })
        })();
        match result {
            Ok(change) => s.change(change),
            Err(e) => s.error(e.to_string()),
        }
    };
    forms::content_with_back(
        s,
        "添加前置规则",
        forms::submit(s, "添加并保存", save),
        scrolled(
            stack()
                .gap_3()
                .child(secondary(move || detail.get().title.clone()).truncate())
                .child(view().gap_1().child(secondary("添加到")).child(picker(
                    "添加到",
                    move || {
                        vec![
                            SelectItem::new(
                                "local",
                                if book.get().profile == "default" {
                                    "默认规则".into()
                                } else {
                                    format!("订阅规则 · {}", book.get().name)
                                },
                            ),
                            SelectItem::new("global", "全局规则"),
                        ]
                    },
                    move || {
                        if global.get() {
                            "global".into()
                        } else {
                            "local".into()
                        }
                    },
                    move |v| global.set(v == "global"),
                )))
                .child(view().gap_1().child(secondary("规则类型")).child(picker(
                    "规则类型",
                    move || {
                        detail
                            .get()
                            .presets
                            .iter()
                            .map(|(kind, _)| SelectItem::new(*kind, *kind))
                            .collect()
                    },
                    move || kind.get(),
                    move |v| {
                        if let Some((_, value)) =
                            detail.get().presets.iter().find(|(name, _)| *name == v)
                        {
                            pattern.set(value.clone());
                            kind.set(v);
                        }
                    },
                )))
                .child(field("匹配内容", "可修改匹配内容", pattern, false))
                .child(proxy_target(book, category, target))
                .child(secondary(
                    "新规则将添加到所选范围的前置规则，保存后应用于后续连接。",
                )),
        ),
        move || {
            s.close();
            s.panel.set(Some(Panel::ConnectionDetail(detail.get())));
        },
    )
}

#[derive(Clone, Copy)]
struct Editor {
    state: State,
    book: Stored<Arc<Book>>,
    global: Signal<bool>,
    code: Signal<bool>,
    global_text: Signal<String>,
    local_text: Signal<String>,
    full_text: Signal<String>,
    full_baseline: Signal<String>,
    binding: Signal<String>,
    sheet: Signal<Sheet>,
    search: Signal<String>,
    category: Signal<String>,
    list: ElementRef,
}

impl Editor {
    fn text(self) -> Signal<String> {
        if self.global.get_untracked() {
            self.global_text
        } else {
            self.local_text
        }
    }

    fn preview(self, global: bool) -> Result<Sheet> {
        self.global_text.with_untracked(|text| {
            self.local_text
                .with_untracked(|local| self.book.get().preview(text, (!global).then_some(local)))
        })
    }

    fn sync_full(self) -> Result<()> {
        if self.book.get().profile != "default" {
            let text = self.full_text.get_untracked();
            let rules = rules_from_full(&text).map_err(|e| anyhow::anyhow!("订阅规则：{e}"))?;
            if document(&rules)? != document(&self.local_text.get_untracked())? {
                self.local_text.set(rules);
            }
        }
        Ok(())
    }

    fn update_full(self, rules: &str) -> Result<()> {
        if self.book.get().profile != "default" {
            let source = self.full_text.get_untracked();
            self.full_text.set(full_document(Some(&source), rules)?);
            let baseline = self.full_baseline.get_untracked();
            self.full_baseline
                .set(full_document(Some(&baseline), rules)?);
        }
        Ok(())
    }

    fn select_binding(self, id: String) {
        let result = (|| -> Result<()> {
            self.sync_full()?;
            ensure!(
                full_document(Some(&self.full_text.get_untracked()), "{}")?
                    == full_document(Some(&self.full_baseline.get_untracked()), "{}")?,
                "请先保存完整 YAML 的修改，再切换绑定"
            );
            let book = self.book.get();
            let source = book.override_sources.get(&id).map(String::as_str);
            let mut rules = self.local_text.get_untracked();
            if let Some(source) = source {
                let existing = rules_from_full(source)?;
                if !empty_edits(&document(&existing)?) {
                    ensure!(
                        empty_edits(&document(&rules)?)
                            || document(&rules)? == document(&existing)?,
                        "目标覆写已有规则，请先清空订阅规则或选择其他覆写"
                    );
                    rules = existing;
                }
            }
            let next = full_document(source, &rules)?;
            self.full_text.set(next.clone());
            self.full_baseline.set(next);
            self.local_text.set(rules);
            self.binding.set(id);
            if !self.code.get_untracked() {
                self.sheet.set(self.preview(false)?);
            }
            Ok(())
        })();
        if let Err(e) = result {
            self.state.error(e.to_string());
        }
    }

    fn switch(self, global: bool, code: bool) {
        if global == self.global.get_untracked() && code == self.code.get_untracked() {
            return;
        }
        self.state.messages().set(None);
        if self.code.get_untracked() && !self.global.get_untracked() {
            if let Err(e) = self.sync_full() {
                self.state.error(e.to_string());
                return;
            }
        }
        if !code {
            match self.preview(global) {
                Ok(sheet) => self.sheet.set(sheet),
                Err(e) => {
                    self.state.error(e.to_string());
                    self.code.set(true);
                    self.global.set(global);
                    return;
                }
            }
        }
        self.search.set(String::new());
        self.global.set(global);
        self.code.set(code);
    }

    fn edit(self, op: impl FnOnce(&Sheet) -> Result<String>) -> bool {
        let result = self.sheet.with_untracked(op).and_then(|text| {
            let book = self.book.get();
            let sheet = if self.global.get_untracked() {
                book.preview(&text, None)?
            } else {
                self.global_text
                    .with_untracked(|global| book.preview(global, Some(&text)))?
            };
            if !self.global.get_untracked() {
                self.update_full(&text)?;
            }
            self.text().set(text);
            self.sheet.set(sheet);
            Ok(())
        });
        match result {
            Ok(()) => {
                self.state.messages().set(None);
                true
            }
            Err(e) => {
                self.state.error(e.to_string());
                false
            }
        }
    }

    fn save(self) {
        if let Err(e) = self.sync_full() {
            self.state.error(e.to_string());
            return;
        }
        let book = self.book.get();
        let global = self
            .global_text
            .with_untracked(|v| (v != &book.global).then(|| v.clone()));
        let local = self
            .local_text
            .with_untracked(|v| (v != &book.local).then(|| v.clone()));
        let binding = self
            .binding
            .with_untracked(|v| (v != &book.binding).then(|| v.clone()));
        for (scope, text) in [(true, &global), (false, &local)] {
            if let Some(text) = text
                && let Err(e) = document(text)
            {
                self.switch(scope, true);
                self.state.error(e.to_string());
                return;
            }
        }
        let override_text = if book.profile != "default" {
            let text = self.full_text.get_untracked();
            let baseline = self.full_baseline.get_untracked();
            (text != baseline).then_some(text)
        } else {
            None
        };
        if global.is_none() && local.is_none() && binding.is_none() && override_text.is_none() {
            self.state.close();
            return;
        }
        self.state.change(Change::RuleOverrides {
            revision: book.revision,
            profile: book.profile.clone(),
            global,
            local,
            binding,
            override_text,
        });
    }

    fn form(
        self,
        kind: Signal<String>,
        pattern: Signal<String>,
        target: Signal<String>,
        no_resolve: Signal<bool>,
        src: Signal<bool>,
    ) -> View {
        let types = move || {
            let mut items: Vec<_> = TYPES.iter().map(|t| SelectItem::new(*t, *t)).collect();
            if !self.book.get().sub_rules.is_empty() {
                items.push(SelectItem::new("SUB-RULE", "SUB-RULE"));
            }
            items
        };
        let sub = computed(move || kind.get() == "SUB-RULE");
        let supports_flag = move || {
            matches!(
                kind.get().as_str(),
                "GEOIP" | "IP-ASN" | "IP-CIDR" | "IP-CIDR6" | "IP-SUFFIX" | "RULE-SET"
            )
        };
        let add = move |append| {
            let ty = kind.get_untracked();
            let form = Form {
                pattern: if ty == "MATCH" {
                    String::new()
                } else {
                    pattern.get_untracked()
                },
                kind: ty,
                target: target.get_untracked(),
                flags: match (no_resolve.get_untracked(), src.get_untracked()) {
                    (true, true) => "no-resolve,src",
                    (true, false) => "no-resolve",
                    (false, true) => "src",
                    _ => "",
                }
                .into(),
                ..Form::default()
            };
            if self.edit(|sheet| {
                let raw = validated_rule(&form)?;
                sheet.add(&raw, append)
            }) {
                pattern.set(String::new());
                self.search.set(String::new());
                let index = if append {
                    self.sheet.with_untracked(|s| {
                        s.rows
                            .iter()
                            .rposition(|r| matches!(r.origin, Origin::Post))
                            .unwrap_or(0)
                    })
                } else {
                    0
                };
                self.list
                    .scroll_to_index(index as u32, Percentage(0.5), px(0.), false);
            }
        };
        stack()
            .gap(px(10.))
            .child(view().gap_1().child(secondary("规则类型")).child(picker(
                "规则类型",
                types,
                move || kind.get(),
                move |v| {
                    if v == "SUB-RULE" {
                        if let Some(name) = self.book.get().sub_rules.first() {
                            target.set(name.clone());
                        }
                    } else if sub.get() {
                        self.category.set("DIRECT".into());
                        target.set("DIRECT".into());
                    }
                    kind.set(v);
                    src.set(false);
                    no_resolve.set(false)
                },
            )))
            .child(dynamic(move || {
                let hint = match kind.get().as_str() {
                    "MATCH" => return view().child(secondary("MATCH 匹配所有剩余请求")),
                    "IP-CIDR" | "SRC-IP-CIDR" => "192.168.0.0/16",
                    "IP-CIDR6" => "2001:db8::/32",
                    "PROCESS-NAME" => "进程名称",
                    "DST-PORT" | "SRC-PORT" | "IN-PORT" => "443",
                    "NETWORK" => "TCP / UDP",
                    "RULE-SET" => "规则集名称",
                    t if t.starts_with("DOMAIN") => "example.com",
                    _ => "输入匹配内容",
                };
                field("匹配内容", hint, pattern, false)
            }))
            .child(dynamic(move || {
                if sub.get() {
                    return view().gap_1().child(secondary("子规则")).child(picker(
                        "子规则",
                        move || {
                            self.book
                                .get()
                                .sub_rules
                                .iter()
                                .map(|name| SelectItem::new(name.clone(), name.clone()))
                                .collect()
                        },
                        move || target.get(),
                        move |v| target.set(v),
                    ));
                }
                proxy_target(self.book, self.category, target)
            }))
            .child(when(supports_flag, move || {
                view()
                    .gap_2()
                    .child(row().child(secondary("不解析域名").flex_1()).child(toggle(
                        "no-resolve",
                        move || no_resolve.get(),
                        move || no_resolve.update(|v| *v = !*v),
                    )))
                    .child(row().child(secondary("匹配源地址").flex_1()).child(toggle(
                        "src",
                        move || src.get(),
                        move || src.update(|v| *v = !*v),
                    )))
            }))
            .child(primary_button("添加前置规则", move || add(false)))
            .child(button("添加后置规则", move || add(true)))
            .child(
                view()
                    .border_t_1()
                    .border_color(border())
                    .pt(px(12.))
                    .gap_2()
                    .child(heading("使用说明"))
                    .child(secondary(
                        "规则从上到下匹配。后置规则排在末尾，遇到 MATCH 时请上移。",
                    ))
                    .child(secondary(
                        "可移动新增规则。删除原规则会屏蔽所有相同条目，支持撤销。",
                    )),
            )
    }

    fn line(self, index: usize, rule: &Row) -> View {
        let (kind, pattern, target) = match Form::parse_rule(&rule.raw) {
            Ok(f) => {
                let pattern = if f.kind == "MATCH" {
                    "其余请求".into()
                } else {
                    f.pattern
                };
                let target = if f.flags.is_empty() {
                    f.target
                } else {
                    format!("{} · {}", f.target, f.flags)
                };
                (f.kind, pattern, target)
            }
            Err(_) => ("原文".into(), rule.raw.to_string(), String::new()),
        };
        let tag = match rule.origin {
            Origin::Missing => "未匹配",
            _ if rule.deleted => "已删除",
            Origin::Pre => "前置",
            Origin::Post => "后置",
            Origin::Global => "全局",
            Origin::Base => "",
        };
        let deleted = rule.deleted;
        let mut actions = row().gap(px(2.));
        for (step, title, path) in [
            (-1, "上移", "M12 20V4M5 11l7-7 7 7"),
            (1, "下移", "M12 4v16M5 13l7 7 7-7"),
        ] {
            let enabled = self.sheet.with_untracked(|s| s.can_move(index, step));
            actions = actions.child(
                icon_button(
                    format!("{title}规则 {}", index + 1),
                    path,
                    muted(),
                    move || {
                        if self.edit(|s| s.move_row(index, step)) {
                            self.search.set(String::new());
                            self.list.scroll_to_index(
                                index.checked_add_signed(step).unwrap() as u32,
                                Percentage(0.5),
                                px(0.),
                                false,
                            );
                        }
                    },
                )
                .disabled(!enabled)
                .opacity(if enabled { 1. } else { 0.32 }),
            );
        }
        let (action, path, color) = if deleted {
            ("撤销删除", "M9 5L3 11l6 6M3 11h12a6 6 0 0 1 6 6", accent())
        } else {
            (
                "删除",
                "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13M10 11v5M14 11v5",
                danger(),
            )
        };
        actions = actions.child(icon_button(
            format!("{action}规则 {}", index + 1),
            path,
            color,
            move || {
                self.edit(|s| s.remove_or_restore(index));
            },
        ));
        let mut info = row().gap(px(6.));
        if !tag.is_empty() {
            info = info.child(secondary(tag).text_color(if deleted { danger() } else { accent() }));
        }
        view().h(px(61.)).pb(px(6.)).child(
            row()
                .flex_1()
                .rounded(px(9.))
                .px(px(9.))
                .bg(surface())
                .gap(px(8.))
                .child(
                    view()
                        .rounded(px(6.))
                        .bg(inset())
                        .px(px(6.))
                        .py(px(4.))
                        .child(secondary(kind).text_size(px(11.))),
                )
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .gap(px(2.))
                        .child(label(pattern).truncate().text_color(if deleted {
                            muted()
                        } else {
                            ink()
                        }))
                        .child(info.child(secondary(target).flex_1().truncate())),
                )
                .child(actions),
        )
    }

    fn rules(self) -> View {
        let rows = computed(move || {
            let q = self.search.get().trim().to_lowercase();
            self.sheet.with(|s| {
                s.rows
                    .iter()
                    .enumerate()
                    .filter(|(_, r)| activity::matches_filter(&q, &r.raw))
                    .map(|(i, _)| i)
                    .collect::<Vec<_>>()
            })
        });
        let body = list(
            move || rows.with(Vec::len),
            move |at| {
                dynamic(move || {
                    let Some(index) = rows.with(|v| v.get(at.index()).copied()) else {
                        return view();
                    };
                    self.sheet.with(|sheet| {
                        sheet
                            .rows
                            .get(index)
                            .map_or_else(view, |r| self.line(index, r))
                    })
                })
            },
        )
        .fade_edges_with(self.list)
        .estimated_item_size(px(61.))
        .flex_1()
        .empty(empty("没有匹配的规则", "可添加规则或清除搜索内容。"));
        view()
            .flex_1()
            .min_w(px(0.))
            .gap_2()
            .child(
                row()
                    .child(heading("当前规则"))
                    .child(secondary(move || format!("{} 条", rows.with(Vec::len))))
                    .child(spacer())
                    .child(
                        input_box("搜索规则", "搜索规则、内容或目标", self.search, false)
                            .w(px(200.)),
                    ),
            )
            .child(body)
    }
}

pub(super) fn panel(s: State, book: Arc<Book>, global: bool) -> View {
    let preview = book.preview(&book.global, (!global).then_some(&book.local));
    let error = preview.as_ref().err().map(ToString::to_string);
    let full = book
        .override_sources
        .get(&book.binding)
        .cloned()
        .unwrap_or_else(|| full_document(None, &book.local).unwrap_or_else(|_| book.local.clone()));
    let editor = Editor {
        state: s,
        book: stored(book.clone()),
        global: signal(global),
        code: signal(error.is_some()),
        global_text: signal(book.global.clone()),
        local_text: signal(book.local.clone()),
        full_text: signal(full.clone()),
        full_baseline: signal(full),
        binding: signal(book.binding.clone()),
        sheet: signal(preview.unwrap_or_default()),
        search: signal(String::new()),
        category: signal("DIRECT".to_owned()),
        list: element_ref(),
    };
    if let Some(message) = error {
        s.error(message);
    }
    let mut bar = row().gap(px(6.));
    for (scope, title) in [
        (true, "全局规则"),
        (
            false,
            if book.profile == "default" {
                "默认规则"
            } else {
                "订阅规则"
            },
        ),
    ] {
        bar = bar.child(chip(
            title,
            move || editor.global.get() == scope,
            move || editor.switch(scope, editor.code.get_untracked()),
        ));
    }
    bar = bar.child(secondary(book.name.clone()).flex_1().truncate());
    for (code, title) in [(false, "图形编辑"), (true, "YAML")] {
        bar = bar.child(chip(
            title,
            move || editor.code.get() == code,
            move || editor.switch(editor.global.get_untracked(), code),
        ));
    }
    let kind = signal("DOMAIN".to_owned());
    let pattern = signal(String::new());
    let target = signal("DIRECT".to_owned());
    let no_resolve = signal(false);
    let src = signal(false);
    let body = view()
        .flex_1()
        .min_h(px(0.))
        .gap_2()
        .child(bar)
        .child(when(
            move || !editor.global.get() && editor.book.get().profile != "default",
            move || {
                row()
                    .gap_2()
                    .child(secondary("规则保存位置"))
                    .child(
                        picker(
                            "绑定覆写",
                            move || {
                                let mut choices = vec![SelectItem::new(
                                    crate::config::rule_edits::NEW_OVERRIDE,
                                    "新建覆写",
                                )];
                                if let Some(c) = s.config() {
                                    choices.extend(
                                        c.items(Kind::Override)
                                            .iter()
                                            .filter(|item| {
                                                crate::config::rule_edits::bindable(item)
                                            })
                                            .map(|item| {
                                                SelectItem::new(
                                                    string(item, "id").to_owned(),
                                                    string(item, "name").to_owned(),
                                                )
                                            }),
                                    );
                                }
                                choices
                            },
                            move || {
                                let id = editor.binding.get();
                                if id.is_empty() {
                                    crate::config::rule_edits::NEW_OVERRIDE.into()
                                } else {
                                    id
                                }
                            },
                            move |id| editor.select_binding(id),
                        )
                        .flex_1(),
                    )
                    .child(secondary("保存后规则随 YAML 覆写共享"))
            },
        ))
        .child(secondary(move || {
            if editor.global.get() {
                "应用到所有订阅。以所选订阅预览，建议使用内置策略或各订阅同名的代理组。"
            } else if editor.book.get().profile == "default" {
                "仅在未选择订阅时生效，排在全局规则之后。"
            } else if !editor.binding.with(String::is_empty) {
                "规则由绑定同一覆写的订阅共享。列表包含全局规则，切换绑定将在保存后生效。"
            } else {
                "首次保存时自动创建覆写。列表已包含全局规则，保存时会一并提交两个范围的修改。"
            }
        }))
        .child(dynamic(move || {
            if editor.code.get() {
                let text = if editor.global.get() {
                    editor.global_text
                } else if editor.book.get().profile == "default" {
                    editor.local_text
                } else {
                    editor.full_text
                };
                return view()
                    .flex_1()
                    .gap_2()
                    .child(secondary(
                        if !editor.global.get() && editor.book.get().profile != "default" {
                            "完整覆写 YAML。rule-overrides 中的规则与图形编辑同步。"
                        } else {
                            "使用 prepend、append 和 delete 调整规则。"
                        },
                    ))
                    .child(area("规则覆写 YAML", "YAML", text));
            }
            row()
                .flex_1()
                .min_h(px(0.))
                .items_stretch()
                .gap(px(14.))
                .pt(px(6.))
                .child(
                    view()
                        .w(move || px((window().width.0 * 0.27).clamp(225., 290.)))
                        .pr(px(14.))
                        .border_r_1()
                        .border_color(border())
                        .child(scrolled(
                            editor.form(kind, pattern, target, no_resolve, src),
                        )),
                )
                .child(editor.rules())
        }));
    forms::content(
        s,
        "规则覆写",
        row()
            .child(secondary(move || {
                let book = editor.book.get();
                let global = editor.global_text.with(|v| v != &book.global);
                let local = editor.local_text.with(|v| v != &book.local)
                    || editor
                        .full_text
                        .with(|v| editor.full_baseline.with(|b| v != b));
                if editor.binding.with(|v| v != &book.binding) {
                    return "规则绑定已修改";
                }
                match (global, local) {
                    (true, true) => "两处修改将一起保存",
                    (true, false) => "全局规则已修改",
                    (false, true) if book.profile == "default" => "默认规则已修改",
                    (false, true) => "订阅规则已修改",
                    _ => "",
                }
            }))
            .child(when(
                move || !editor.global.get() && editor.book.get().profile != "default",
                move || {
                    button("导出覆写", move || {
                        let text = editor.full_text.get_untracked();
                        library::save_as(s, "override.yaml", move |path| {
                            match std::fs::write(path, text) {
                                Ok(()) => s.notify("已导出覆写"),
                                Err(e) => s.error(format!("导出覆写失败：{e}")),
                            }
                        });
                    })
                },
            ))
            .child(forms::submit(s, "保存", move || editor.save())),
        body,
    )
}
