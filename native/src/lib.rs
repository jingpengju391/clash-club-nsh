pub mod config;
pub mod engine;
pub mod storage;
pub mod themes;
mod ui;

use engine::{events::Action, service::Client};
use nsh_core::desktop::{TitleBarOptions, TitleBarStyle, WindowAttributes, WindowKind};
use nsh_core::element::desktop::{
    current_window, on_app_quit, on_quit_request, on_reopen, window as app_window,
};
use nsh_core::prelude::*;

#[native_module("clash-party/native")]
fn native(registry: &mut Registry) {
    registry.register::<App>();
}

#[component]
pub fn App() -> impl IntoElement {
    let state = ui::State::new();
    let service = storage::data_dir().and_then(|root| Client::start(root, storage::assets()?));
    match service {
        Ok((client, mut events)) => {
            state.client.replace(Some(client.clone()));
            on_app_quit(move || {
                let client = client.clone();
                async move {
                    client.shutdown().await;
                }
            });
            let handle = spawn(async move {
                while let Some(event) = events.recv().await {
                    state.receive(event)
                }
            });
            cleanup(move || handle.cancel());
        }
        Err(err) => {
            state.offline.set(true);
            state.error(format!("{err:#}"));
        }
    }
    on_quit_request(move || state.quit());
    on_reopen(move || state.show());
    ui::tray(state);
    let routes = computed(move || state.needs_routes());
    effect(move || {
        let visible = state.open.get() && !state.minimized.get();
        if !visible {
            state.discard_page_data()
        }
        let page = visible.then(|| state.page.get());
        if state.client.with(|c| c.is_some()) {
            state.send(
                if page == Some(engine::events::Page::Overview) && routes.get() {
                    Action::ViewRoutes
                } else {
                    Action::View(page)
                },
            )
        }
    });
    window(state)
}

fn window(state: ui::State) -> impl IntoElement {
    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(892.), px(600.))));
    if cfg!(target_os = "macos") {
        let mut bar = TitleBarOptions::default();
        bar.style = TitleBarStyle::Hidden;
        bar.height = Some(px(38.));
        bar.controls_offset = Some(point(px(17.), px(14.)));
        attrs.title_bar = Some(bar);
    }
    app_window()
        .id("main")
        .kind(WindowKind::Normal)
        .title("Clash Party")
        .default_size(size(px(1120.), px(740.)))
        .restore_bounds(true)
        .attributes(move || {
            use nsh_core::desktop::WindowLevel;
            let mut active = attrs.clone();
            active.level = Some(if state.pinned.get() {
                WindowLevel::Floating
            } else {
                WindowLevel::Normal
            });
            active
        })
        .open(move || state.open.get())
        .on_open_change(move |e| state.open.set(e.open))
        .content(move || {
            let handle = current_window();
            let observed = handle.clone();
            effect(move || {
                state
                    .minimized
                    .set(observed.state().is_some_and(|s| s.minimized))
            });
            effect(move || {
                if state.focus.get() {
                    handle.focus();
                    state.focus.set(false)
                }
            });
            ui::shell(state)
        })
}
