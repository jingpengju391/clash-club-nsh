pub mod config;
pub mod engine;
mod login;
#[cfg(target_os = "macos")]
pub use login::observe_login;
pub mod storage;
pub mod themes;
mod ui;

const APP_NAME: &str = env!("CLASH_CLUB_APP_NAME");

const DISPLAY_VERSION: &str = concat!(
    env!("CLASH_CLUB_VERSION"),
    " Build ",
    env!("CLASH_CLUB_BUILD")
);

use engine::service::Client;
#[cfg(target_os = "linux")]
use gtk4::prelude::{Cast, GtkWindowExt};
use nsh_core::desktop::{
    TitleBarControls, TitleBarOptions, TitleBarStyle, WindowAttributes, WindowKind,
};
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
    #[cfg(target_os = "linux")]
    set_linux_window_icon();
    let state = ui::State::new();
    let service = storage::data_dir().and_then(|root| Client::start(root, storage::assets()?));
    match service {
        Ok((client, mut events)) => {
            state.open.set(false);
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
    // Let AppKit keep system termination pending until the service has restored networking.
    #[cfg(target_os = "macos")]
    nsh_core::element::desktop::set_quit_request_options(
        nsh_core::desktop::QuitRequestOptions::default().system(true),
    );
    on_reopen(move || state.show());
    ui::tray(state);
    bind_view(state);
    window(state)
}

fn bind_view(state: ui::State) {
    effect(move || {
        let visible = state.visible();
        if !visible {
            // A frozen table is a user snapshot we cannot fetch again.
            if !state.open.get_untracked() || !state.paused.get_untracked() {
                state.discard_page_data();
            }
            // NSH's background trim can run before the view and its last
            // service batch are dropped. Return newly idle pages once, after
            // teardown. Reopening the window cancels the pending trim.
            let trim = nsh_core::element::set_timeout(std::time::Duration::from_secs(1), || {
                nsh_core::image::budget().clear();
            });
            cleanup(move || trim.cancel());
        }
        let page = visible.then(|| state.page.get());
        if state.client.with(|c| c.is_some()) {
            state.send(state.view_subscription(page))
        }
    });
}

fn window(state: ui::State) -> impl IntoElement {
    let mut attrs = WindowAttributes::default();
    attrs.min_size = Some(Some(size(px(892.), px(600.))));
    if cfg!(any(target_os = "macos", target_os = "linux")) {
        let mut bar = TitleBarOptions::default();
        bar.style = TitleBarStyle::Hidden;
        bar.height = Some(px(ui::TITLE_BAR_HEIGHT));
        #[cfg(target_os = "linux")]
        {
            bar.controls = TitleBarControls::App;
        }
        attrs.title_bar = Some(bar);
    }
    app_window()
        .id("main")
        .kind(WindowKind::Normal)
        .title(if cfg!(target_os = "linux") {
            "Clash Club"
        } else {
            APP_NAME
        })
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
            if let Some(backdrop) = state.window_backdrop() {
                active.backdrop = Some(backdrop);
                active.transparent = Some(true);
            } else {
                active.backdrop = Some(nsh_core::desktop::Backdrop::None);
                active.transparent = Some(false);
            }
            active
        })
        .open(move || state.open.get())
        .on_open_change(move |e| state.open.set(e.open))
        .content(move || {
            let handle = current_window();
            let observed = handle.clone();
            effect(move || {
                // Losing focus or being covered does not hide the window.
                state
                    .hidden
                    .set(observed.state().is_some_and(|s| s.minimized || !s.visible))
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

#[cfg(target_os = "linux")]
fn set_linux_window_icon() {
    gtk4::glib::idle_add_once(|| {
        gtk4::Window::set_default_icon_name("clash-club-window");
        for widget in gtk4::Window::list_toplevels() {
            if let Ok(window) = widget.downcast::<gtk4::Window>() {
                window.set_icon_name(Some("clash-club-window"));
            }
        }
    });
}
