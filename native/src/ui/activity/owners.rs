use super::*;
use crate::engine::api::Metadata;
use nsh_core::element::ImageSrc;
use std::{collections::HashMap, path::Path};

// Nested helpers (e.g. a browser's renderer) share the outer app's icon.
fn bundle(path: &str) -> Option<&str> {
    if !path.starts_with('/') {
        return None;
    }
    for suffix in [".app", ".xpc"] {
        if let Some((i, _)) = path.match_indices(suffix).find(|(i, _)| {
            let rest = &path[*i + suffix.len()..];
            rest.is_empty() || rest.starts_with('/')
        }) {
            return Some(&path[..i + suffix.len()]);
        }
    }
    None
}

fn key(meta: &Metadata, by_process: bool) -> &str {
    let path = meta.process_path.as_str();
    if path.is_empty() {
        return &meta.process;
    }
    if by_process {
        path
    } else {
        bundle(path).unwrap_or(path)
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Owner {
    key: String,
    name: String,
    icon: String,
}

impl Owner {
    fn new(meta: &Metadata, by_process: bool) -> Self {
        let path = &meta.process_path;
        let app = bundle(path);
        let name = if !by_process && let Some(app) = app {
            Path::new(app)
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or(app)
        } else if !meta.process.is_empty() {
            &meta.process
        } else if !path.is_empty() {
            path.rsplit(['/', '\\']).next().unwrap_or(path)
        } else {
            "未知进程"
        };
        let icon = app.unwrap_or(path);
        Self {
            key: key(meta, by_process).to_owned(),
            name: name.to_owned(),
            icon: icon.to_owned(),
        }
    }
}

#[derive(Clone, Copy)]
pub(in crate::ui) struct Selection {
    by_process: Signal<bool>,
    selected: Signal<Option<Owner>>,
}

impl Selection {
    pub(in crate::ui) fn new() -> Self {
        Self {
            by_process: signal(false),
            selected: signal(None),
        }
    }

    pub(super) fn filter(self) -> impl Fn(&Metadata) -> bool {
        let process = self.by_process.get();
        let selected = self.selected.get();
        move |meta| {
            selected
                .as_ref()
                .is_none_or(|o| key(meta, process) == o.key)
        }
    }

    pub(super) fn modes(self) -> View {
        row()
            .gap(px(5.))
            .children([("应用", false), ("进程", true)].map(|(title, mode)| {
                chip(
                    title,
                    move || self.by_process.get() == mode,
                    move || {
                        if self.by_process.get_untracked() != mode {
                            self.selected.set(None);
                            self.by_process.set(mode);
                        }
                    },
                )
                .px(connection_chip_padding)
            }))
    }

    pub(super) fn empty(self, s: State) -> View {
        dynamic_view(move || {
            if self.selected.with(Option::is_some)
                && s.filter.with(|q| q.trim().is_empty())
                && !s.paused.get()
            {
                return empty("暂无活动连接", "所选应用或进程的新连接会显示在这里。").child(
                    button("查看全部连接", move || self.selected.set(None)),
                );
            }
            no_items(
                s,
                Page::Connections,
                "连接",
                "暂无连接",
                "发起网络请求后可在这里查看。",
            )
        })
    }
}

// Each snapshot is grouped by borrowed paths. Only distinct owners need owned strings.
fn groups(data: &Connections, process: bool, selected: Option<Owner>) -> Vec<(Owner, usize)> {
    let mut counts = HashMap::new();
    for c in &data.connections {
        let meta = &c.metadata;
        let item = counts
            .entry(key(meta, process))
            .or_insert_with(|| (Owner::new(meta, process), 0));
        item.1 += 1;
    }
    let missing = selected.filter(|o| !counts.contains_key(o.key.as_str()));
    let mut groups: Vec<_> = counts.into_values().collect();
    if let Some(owner) = missing {
        groups.push((owner, 0));
    }
    // Keep click targets in place when byte and connection counts change.
    groups.sort_unstable_by(|(a, _), (b, _)| {
        (a.key.is_empty(), &a.name, &a.key).cmp(&(b.key.is_empty(), &b.name, &b.key))
    });
    groups
}

#[cfg(target_os = "linux")]
fn desktop_entry(path: &Path) -> Option<std::path::PathBuf> {
    use gio::{AppInfo, glib, prelude::*};
    let mut dirs = glib::system_data_dirs();
    dirs.insert(0, glib::user_data_dir());
    AppInfo::all().into_iter().find_map(|app| {
        let exe = app.executable()?;
        if exe != path && (exe.is_absolute() || exe.file_name() != path.file_name()) {
            return None;
        }
        let id = app.id()?;
        dirs.iter()
            .map(|dir| dir.join("applications").join(id.as_str()))
            .find(|file| file.is_file())
    })
}

fn load_icon(path: &str) -> Option<file_icon_provider::Icon> {
    let path = Path::new(path);
    if !path.is_absolute() {
        return None;
    }
    #[cfg(target_os = "macos")]
    return objc2::rc::autoreleasepool(|_| file_icon_provider::get_file_icon(path, 48).ok());
    #[cfg(target_os = "windows")]
    {
        if !matches!(
            path.components().next()?.as_os_str().to_str()?.as_bytes(),
            [_, b':']
        ) || !path.extension()?.eq_ignore_ascii_case("exe")
        {
            return None;
        }
        file_icon_provider::get_file_icon(path, 48).ok()
    }
    #[cfg(target_os = "linux")]
    return file_icon_provider::get_file_icon(desktop_entry(path)?, 48).ok();
}

type Icons = Stored<HashMap<String, Option<ImageSrc>>>;

fn app_icon(path: String, cache: Icons) -> View {
    let frame = view()
        .size(px(24.))
        .flex_shrink_0()
        .items_center()
        .justify_center();
    if matches!(path.as_str(), "concord" | "mihomo") {
        return frame.child(image(logo(false)).size(px(22.)));
    }
    let cached = cache.with(|icons| icons.get(&path).cloned());
    let src = state::live(cached.clone().flatten());
    if cached.is_none() && !path.is_empty() {
        let job = spawn(async move {
            let result = blocking(move || {
                let icon = load_icon(&path);
                (path, icon)
            })
            .await;
            if let Ok((path, icon)) = result {
                let icon = icon.map(|i| ImageSrc::rgba(i.width, i.height, i.pixels));
                cache.with(|icons| {
                    if icons.len() >= 256 {
                        icons.clear();
                    }
                    icons.insert(path, icon.clone());
                });
                src.set(icon);
            }
        });
        cleanup(move || job.cancel());
    }
    frame.child(dynamic(move || match src.get() {
        Some(icon) => view().child(image(icon).size(px(24.))),
        None => view().child(icon("M3 4h18v13H3zM8 21h8M12 17v4", 18., muted())),
    }))
}

fn item(
    selection: Selection,
    owner: Option<Owner>,
    count: impl Fn() -> usize + 'static,
    cache: Icons,
) -> View {
    let title = owner
        .as_ref()
        .map_or("全部连接", |o| o.name.as_str())
        .to_string();
    let symbol = match &owner {
        Some(o) => app_icon(o.icon.clone(), cache),
        None => view()
            .size(px(24.))
            .items_center()
            .justify_center()
            .child(icon(Page::Connections.path(), 17., accent())),
    };
    let target = owner.clone();
    let active = computed(move || {
        selection
            .selected
            .with(|s| s.as_ref().map(|o| &o.key) == owner.as_ref().map(|o| &o.key))
    });
    control(format!("筛选 · {title}"), move || {
        selection.selected.set(target.clone())
    })
    .accessibility_state(move || selected_state(active.get()))
    .flex_row()
    .items_center()
    .h(px(42.))
    .px(px(7.))
    .gap(px(7.))
    .bg(move || if active.get() { tint() } else { surface() })
    .hover(|v| v.bg(hover()))
    .child(symbol)
    .child(
        label(title)
            .flex_1()
            .min_w(px(0.))
            .truncate()
            .text_color(move || if active.get() { accent() } else { ink() }),
    )
    .child(secondary(move || count().to_string()).flex_shrink_0())
}

pub(super) fn panel(s: State) -> View {
    let selection = s.connection_owner;
    let cache = stored(HashMap::new());
    let owners = computed(move || {
        s.connections
            .with(|data| groups(data, selection.by_process.get(), selection.selected.get()))
    });
    card()
        .w(|| px((window().width.0 * 0.19).clamp(173., 260.)))
        .min_h(px(0.))
        .p(px(8.))
        .gap(px(5.))
        .child(item(
            selection,
            None,
            move || s.connections.with(|c| c.connections.len()),
            cache,
        ))
        .child(view().h(px(1.)).bg(border()))
        .child(
            list(
                move || owners.with(Vec::len),
                move |at| {
                    let owner = computed(move || {
                        owners.with(|v| v.get(at.index()).map(|(o, _)| o.clone()))
                    });
                    dynamic_view(move || {
                        owner.get().map_or_else(view, |o| {
                            item(
                                selection,
                                Some(o),
                                move || owners.with(|v| v.get(at.index()).map_or(0, |(_, n)| *n)),
                                cache,
                            )
                        })
                    })
                },
            )
            .key_at(move |i| owners.with(|v| v.get(i).map(|(o, _)| o.key.clone())))
            .fade_edges()
            .estimated_item_size(px(42.))
            .flex_1(),
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selected_owner_survives_a_gap_and_does_not_match_a_namesake() {
        let owner = Owner::new(
            &Metadata {
                process: "browser".into(),
                process_path: "/opt/one/browser".into(),
                ..Default::default()
            },
            true,
        );
        let mut data = Connections::default();
        assert_eq!(groups(&data, true, Some(owner.clone()))[0].1, 0);
        let mut c = crate::engine::api::Connection::default();
        c.metadata.process = "browser".into();
        c.metadata.process_path = "/opt/two/browser".into();
        data.connections.push(c);
        let rows = groups(&data, true, Some(owner));
        assert_eq!(rows.len(), 2);
        assert_eq!((rows[0].1, rows[1].1), (0, 1));
    }

    #[cfg(target_os = "macos")]
    #[test]
    #[ignore = "needs a macOS desktop session"]
    fn macos_application_icon_has_pixels() {
        let icon = load_icon("/System/Applications/Utilities/Terminal.app").unwrap();
        assert_eq!((icon.width, icon.height), (48, 48));
        assert!(icon.pixels.as_chunks::<4>().0.iter().any(|px| px[3] > 0));
    }
}
