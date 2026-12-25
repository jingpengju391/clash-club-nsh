#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
use nsh_platform_linux as platform;
#[cfg(target_os = "macos")]
use nsh_platform_macos as platform;
#[cfg(target_os = "windows")]
use nsh_platform_windows as platform;

fn main() -> impl std::process::Termination {
    #[cfg(target_os = "macos")]
    clash_club_native::observe_login();
    let meta: serde_json::Value =
        serde_json::from_str(include_str!(concat!(env!("OUT_DIR"), "/nsh.json")))
            .expect("invalid embedded manifest");
    let root = platform::Root::of::<clash_club_native::App>()
        .app_id(meta["id"].as_str().unwrap())
        .capabilities_json(&meta["capabilities"].to_string())
        .application_json(&meta["application"].to_string());
    platform::run_app(
        platform::AppSource::Rust(root),
        platform::AppOptions {
            title: if cfg!(target_os = "linux") {
                "Clash Club".into()
            } else {
                meta["name"].as_str().unwrap().into()
            },
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            app_id: if cfg!(target_os = "linux") {
                "clash.club".into()
            } else {
                meta["id"].as_str().unwrap().into()
            },
            #[cfg(target_os = "windows")]
            icon: std::env::current_exe()
                .ok()
                .map(|p| p.with_file_name("icon.ico"))
                .filter(|p| p.is_file()),
            size: (1120, 740),
            login_item: true,
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            single_instance: true,
            ..Default::default()
        },
    )
}
