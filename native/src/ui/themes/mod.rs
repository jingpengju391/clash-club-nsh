mod dashboard;
mod displays;
mod frame;
mod pages;
mod palette;
mod plot;
mod previews;
mod routes;
mod services;
mod thumbnail;
use super::*;
use crate::themes::{BUILTINS, Destination, EXAMPLES, Example, Plot, Plugin, Preferences, Store};
use nsh_core::file_dialog::{FileFilter, OpenDialog, SaveDialog};
use std::sync::Arc;

pub(super) use dashboard::overview;
pub(super) use frame::workspace;
pub(super) use pages::custom_page;
pub(super) use plot::chart;
pub(super) use services::{Results, service_panel};

#[derive(Clone, Copy)]
pub(super) struct Selection {
    library: Signal<Arc<Store>>,
    active: Signal<Arc<Plugin>>,
    preferences: Signal<Preferences>,
    dashboard_height: Signal<f32>,
    preview: Signal<Option<Arc<Plugin>>>,
}

impl Selection {
    pub fn new() -> Self {
        Self {
            library: signal(Arc::default()),
            active: signal(Arc::new(BUILTINS[0].clone())),
            preferences: signal(Preferences::default()),
            dashboard_height: signal(0.),
            preview: signal(None),
        }
    }

    pub(super) fn current<T>(self, f: impl FnOnce(&Plugin) -> T) -> T {
        if let Some(p) = self.preview.get() {
            f(&p)
        } else {
            self.active.with(|p| f(p))
        }
    }

    pub fn node_row(self) -> Option<crate::themes::NodeRow> {
        self.current(|p| p.nodes.as_ref().map(|rows| *rows.at(frame::compact())))
    }

    pub fn has_dashboard(self) -> bool {
        self.current(|p| p.layouts.is_some())
    }

    pub fn full_bleed(self) -> bool {
        self.current(|p| p.full_bleed)
    }

    pub fn needs_routes(self) -> bool {
        self.current(|p| {
            p.layouts.as_ref().is_some_and(|layout| {
                layout
                    .wide
                    .iter()
                    .chain(&layout.compact)
                    .any(crate::themes::Widget::needs_routes)
            })
        })
    }

    pub fn saved(self, store: Arc<Store>) {
        let plugin = store.active();
        if self.active.with_untracked(|p| **p != *plugin) {
            self.active.set(Arc::new(plugin.clone()));
        }
        self.preferences.set(store.preferences(plugin));
        self.library.set(store);
        if self.preview.with_untracked(Option::is_some) {
            self.preview.set(None);
        }
    }

    pub fn try_plugin(self, plugin: Arc<Plugin>) {
        self.preferences.set(
            self.library
                .with_untracked(|store| store.preferences(&plugin)),
        );
        self.preview.set(Some(plugin));
    }

    fn cancel(self, s: State) {
        s.leave_theme_pages();
        self.preferences.set(
            self.library
                .with_untracked(|store| store.preferences(store.active())),
        );
        self.preview.set(None);
    }

    fn change(self, s: State, update: impl FnOnce(&mut Preferences)) {
        if pending(s) {
            return;
        }
        let mut prefs = self.preferences.get_untracked();
        update(&mut prefs);
        if self.preview.with_untracked(Option::is_some) {
            self.preferences.set(prefs);
        } else {
            let store = self.library.get_untracked();
            s.send(Action::SaveThemes(Arc::new(
                store.with_preferences(store.active(), prefs),
            )));
        }
    }

    fn resolve(self, destination: &Destination) -> Option<Page> {
        self.current(|plugin| destination.resolve(plugin))
    }

    fn setting(self, key: &str) -> bool {
        self.current(|p| self.preferences.with(|prefs| prefs.setting(p, key)))
    }

    fn order(self) -> Vec<Destination> {
        let order = self.preferences.with(|prefs| prefs.order.clone());
        if order.is_empty() {
            self.current(Plugin::navigation)
        } else {
            order
        }
    }
}

pub(super) fn bind(s: State) {
    effect(move || {
        let (palette, radius) = s.themes.current(Palette::for_plugin);
        if !s.needs_routes() {
            s.routes.set(None);
        }
        nsh_core::element::set_tokens(palette.tokens(radius));
    });
}

fn pending(s: State) -> bool {
    s.feedback.has(|i| matches!(i, feedback::Intent::Theme))
}

fn choose_file(s: State, export: Option<Example>) {
    spawn(async move {
        let filter = FileFilter::new("JavaScript 主题", ["js"]);
        let path = if let Some(example) = export {
            pick_save_path(
                SaveDialog::new()
                    .title("保存主题插件示例")
                    .file_name(example.filename())
                    .filter(filter),
            )
            .await
        } else {
            let dialog = OpenDialog::files()
                .title("选择可信的 JavaScript 主题插件")
                .filter(filter);
            pick_paths(dialog)
                .await
                .map(|paths| paths?.into_iter().next())
        };
        match path {
            Ok(Some(path)) => {
                s.notice.set(None);
                s.send(if let Some(example) = export {
                    Action::ExportThemeExample(example, path)
                } else {
                    Action::InspectTheme(path)
                });
            }
            Ok(None) => {}
            Err(e) => s.error(e),
        }
    });
}

pub(super) fn preview_bar(s: State) -> impl IntoElement {
    dynamic(move || {
        let Some(plugin) = s.themes.preview.get() else {
            return view();
        };
        let library = s.themes.library.get();
        let old = library.plugins.iter().find(|p| p.id == plugin.id);
        let action = if plugin.builtin() || old == Some(&plugin) {
            "使用主题"
        } else if old.is_some() {
            "更新并使用"
        } else {
            "安装并使用"
        };
        let title = if let Some(old) = old.filter(|p| **p != *plugin) {
            format!("将替换「{}」v{} · {}", old.name, old.version, old.author)
        } else {
            format!("{}  ·  v{}", plugin.author, plugin.version)
        };
        on_key("escape", move |_| {
            if !s.palette.get_untracked() && !pending(s) {
                s.themes.cancel(s);
            }
        });
        transitions::appear(
            row()
                .flex_shrink_0()
                .bg(surface())
                .border_1()
                .border_color(selected_edge())
                .rounded(px(10.))
                .px(px(12.))
                .py(px(7.))
                .child(
                    view()
                        .flex_1()
                        .min_w(px(0.))
                        .child(
                            label(format!("正在预览 · {}", plugin.name))
                                .font_weight(FontWeight::SEMIBOLD)
                                .truncate(),
                        )
                        .child(secondary(title.clone()).truncate().tooltip(hint(title))),
                )
                .child(
                    when(
                        move || s.page.get() == Page::Themes,
                        move || button("查看概览", move || s.goto(Page::Overview)),
                    )
                    .otherwise(move || button("返回商店", move || s.goto(Page::Themes))),
                )
                .child(button("取消预览", move || s.themes.cancel(s)).disabled(move || pending(s)))
                .child(
                    primary_button(action, move || {
                        let prefs = s.themes.preferences.get_untracked();
                        let next = library.with_preferences(&plugin, prefs);
                        s.send(Action::SaveThemes(Arc::new(next)));
                    })
                    .disabled(move || pending(s)),
                ),
        )
    })
}

pub(super) fn preview(s: State, plugin: Arc<Plugin>) {
    let page = if !plugin.pages.is_empty() && plugin.shell.is_none() && plugin.layouts.is_none() {
        Page::Custom(0)
    } else if plugin.nodes.is_some() && plugin.layouts.is_none() && plugin.shell.is_none() {
        Page::Proxies
    } else if plugin.shell.is_some() || plugin.layouts.is_some() {
        Page::Overview
    } else {
        Page::Themes
    };
    s.themes.try_plugin(plugin);
    s.goto(page);
}

fn tile(s: State, plugin: &Plugin, library: &Store, example: Option<Example>) -> View {
    let name = plugin.name.clone();
    let selected = library.active() == plugin;
    let preview = s.themes.preview.with(|p| p.as_deref() == Some(plugin));
    let id = plugin.id.clone();
    let builtin = plugin.builtin();
    let installed = !builtin && library.plugins.contains(plugin);
    let byline = if let Some(example) = example {
        match example {
            Example::Sunset => "全景概览 · 功能卡片 · 导航排序",
            Example::Tidal => "顶部导航 · 分栏概览",
            Example::Pulse => "图标侧栏 · 右侧控制台",
        }
        .to_owned()
    } else if builtin {
        plot::label(&plugin.chart).to_owned()
    } else {
        format!("{} · v{}", plugin.author, plugin.version)
    };
    let (paint, radius) = Palette::for_plugin(plugin);
    let graph = thumbnail::thumbnail(plugin, paint);
    let plugin = Arc::new(plugin.clone());
    let preview_button = control(format!("预览主题 {name}"), move || {
        self::preview(s, plugin.clone())
    })
    .disabled(move || pending(s))
    .accessibility_state(selected_state(selected || preview))
    .bg(paint.canvas)
    .border_color(if preview || selected {
        selected_edge()
    } else {
        border()
    })
    .rounded(px(radius.clamp(5., 14.)))
    .overflow_hidden()
    .hover(|h| h.border_color(accent()))
    .child(graph);
    let mut footer = row().gap(px(6.)).child(
        view()
            .flex_1()
            .min_w(px(0.))
            .gap(px(2.))
            .child(
                label(name.clone())
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .tooltip(hint(name.clone())),
            )
            .child(
                secondary(byline.clone())
                    .text_size(px(11.))
                    .truncate()
                    .tooltip(hint(byline)),
            ),
    );
    footer = footer.child(
        secondary(if preview {
            "预览中"
        } else if selected {
            "使用中"
        } else {
            "预览"
        })
        .text_color(if preview || selected {
            accent()
        } else {
            muted()
        }),
    );
    if let Some(example) = example {
        footer = footer.child(
            button("保存 JS", move || choose_file(s, Some(example)))
                .label(format!("保存示例 {name}"))
                .tooltip(hint("保存原始示例代码，修改后可导入预览"))
                .disabled(move || pending(s)),
        );
    }
    if installed {
        footer = footer.child(
            icon_button(
                format!("移除主题 {name}"),
                CLOSE_ICON,
                muted(),
                move || {
                    let store = s.themes.library.get_untracked();
                    s.confirm(
                        format!("移除「{name}」"),
                        if selected {
                            "将恢复经典橙。原始 JS 文件不受影响。"
                        } else {
                            "只移除本地安装的主题，原始 JS 文件不受影响。"
                        },
                        Action::SaveThemes(Arc::new(store.remove(&id))),
                    );
                },
            )
            .disabled(move || pending(s)),
        );
    }
    view()
        .flex_1()
        .min_w(px(0.))
        .gap(px(8.))
        .child(preview_button)
        .child(footer)
}

fn catalog<'a>(
    s: State,
    items: impl IntoIterator<Item = &'a Plugin>,
    library: &Store,
    cols: usize,
) -> View {
    let data = items.into_iter().collect::<Vec<_>>();
    view().gap(px(18.)).children(data.chunks(cols).map(|line| {
        row()
            .gap(px(16.))
            .items_stretch()
            .children(line.iter().map(|&plugin| {
                let example = EXAMPLES
                    .iter()
                    .find(|(_, p)| p == plugin)
                    .map(|(example, _)| *example);
                tile(s, plugin, library, example)
            }))
            .children((line.len()..cols).map(|_| spacer()))
    }))
}

pub(super) fn page(s: State) -> View {
    let cols = computed(|| match window().width.0 {
        n if n < 1000. => 2,
        n if n < 1360. => 3,
        _ => 4,
    });
    view()
        .flex_1()
        .gap(px(12.))
        .child(
            row()
                .flex_wrap()
                .child(settings::appearance(s))
                .child(spacer())
                .child(
                    primary_button("导入 JS 插件", move || choose_file(s, None))
                        .disabled(move || pending(s)),
                ),
        )
        .child(secondary(
            "点选预览，按 Esc 还原。导入时会运行脚本，请只选择可信的 .js 文件。",
        ))
        .child(scrolled(view().pb_4().child(dynamic(move || {
            let store = s.themes.library.get();
            let mut body = view().gap(px(14.));
            if !store.plugins.is_empty() {
                body = body.child(heading("已安装插件")).child(catalog(
                    s,
                    &store.plugins,
                    &store,
                    cols.get(),
                ));
            }
            let available = EXAMPLES
                .iter()
                .map(|(_, p)| p)
                .filter(|p| !store.plugins.contains(p))
                .collect::<Vec<_>>();
            if !available.is_empty() {
                body = body.child(heading("整窗插件示例")).child(catalog(
                    s,
                    available,
                    &store,
                    cols.get().min(3),
                ));
            }
            body.child(heading("内置主题"))
                .child(catalog(s, BUILTINS.iter(), &store, cols.get()))
        }))))
}
