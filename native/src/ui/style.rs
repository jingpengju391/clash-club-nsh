use nsh_base::input;
use nsh_core::{element::ImageSrc, prelude::*};

macro_rules! colors {
    ($($name:ident:$light:literal,$dark:literal);* $(;)?) => {$(
        pub fn $name()->AdaptiveColor{AdaptiveColor::new(rgba($light),rgba($dark))}
    )*}
}

colors! {
    canvas:0xf6f7fbff,0x15161dff;
    rail:0xeceef9ff,0x1c1d29ff;
    surface:0xffffffff,0x242631ff;
    inset:0xf0f2f8ff,0x303240ff;
    hover:0xe5e8f4ff,0x3b3e50ff;
    border:0xdde1edff,0x393c4cff;
    ink:0x202239ff,0xf4f5fbff;
    muted:0x565e76ff,0xb4bbd2ff;
    accent:0x5344caff,0xb7afffff;
    primary:0x5444cbff,0x6251d8ff;
    on_primary:0xffffffff,0xffffffff;
    tint:0xe8e5ffff,0x383454ff;
    good:0x057459ff,0x5ddab9ff;
    ok_bg:0xe1f5ecff,0x193e35ff;
    danger:0xac2c45ff,0xff99acff;
    danger_bg:0xffebefff,0x482733ff;
}

pub fn bytes(n: u64) -> String {
    let units = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = n as f64;
    let mut i = 0;
    while v >= 1024. && i < units.len() - 1 {
        v /= 1024.;
        i += 1;
    }
    if i == 0 {
        format!("{n} B")
    } else {
        format!("{v:.1} {}", units[i])
    }
}
pub fn rate(n: u64) -> String {
    format!("{}/s", bytes(n))
}

pub fn label(s: impl IntoReactive<SharedString>) -> Text {
    text(s).text_size(px(13.)).text_color(ink())
}
pub fn secondary(s: impl IntoReactive<SharedString>) -> Text {
    text(s).text_size(px(12.)).text_color(muted())
}
pub fn heading(s: impl IntoReactive<SharedString>) -> Text {
    text(s)
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(ink())
        .role(AccessibilityRole::Header)
}
pub fn row() -> View {
    view().flex_row().items_center().gap(px(10.))
}
pub fn spacer() -> View {
    view().flex_1()
}
pub fn card() -> View {
    view()
        .bg(surface())
        .rounded(px(14.))
        .border_1()
        .border_color(border())
        .p(px(16.))
        .gap(px(12.))
        .flex_shrink_0()
}
pub fn section(title: &'static str) -> View {
    card().child(heading(title))
}
pub fn stack() -> View {
    view().gap(px(16.)).pb_4().w_full()
}
pub fn scrolled(v: impl IntoElement) -> View {
    view().flex_1().child(scroll().flex_1().child(v))
}

pub fn control(title: impl Into<String>, click: impl Fn() + 'static) -> View {
    let title = title.into();
    view()
        .role(AccessibilityRole::Button)
        .label(title)
        .focusable(true)
        .cursor_pointer()
        .border_2()
        .border_color(rgba(0))
        .rounded(px(9.))
        .focus_visible(|s| s.border_color(accent()))
        .active(|s| s.opacity(0.72))
        .disabled_style(|s| s.opacity(0.50))
        .on_press(click)
}
pub fn button(title: impl Into<String>, click: impl Fn() + 'static) -> View {
    let title = title.into();
    control(title.clone(), click)
        .px(px(11.))
        .min_h(px(34.))
        .py(px(5.))
        .bg(inset())
        .hover(|s| s.bg(hover()))
        .flex_shrink_0()
        .justify_center()
        .items_center()
        .child(label(title).font_weight(FontWeight::MEDIUM))
}
pub fn primary_button(title: impl Into<String>, click: impl Fn() + 'static) -> View {
    let title = title.into();
    control(title.clone(), click)
        .px(px(13.))
        .min_h(px(35.))
        .py(px(5.))
        .bg(primary())
        .hover(|s| s.opacity(0.88))
        .flex_shrink_0()
        .justify_center()
        .items_center()
        .child(
            label(title)
                .text_color(on_primary())
                .font_weight(FontWeight::SEMIBOLD),
        )
}
pub fn destructive(title: impl Into<String>, click: impl Fn() + 'static) -> View {
    let title = title.into();
    control(title.clone(), click)
        .px(px(11.))
        .min_h(px(34.))
        .py(px(5.))
        .bg(danger_bg())
        .hover(|s| s.opacity(0.82))
        .flex_shrink_0()
        .justify_center()
        .items_center()
        .child(
            label(title)
                .text_color(danger())
                .font_weight(FontWeight::MEDIUM),
        )
}
pub fn chip(
    title: impl Into<String>,
    selected: impl Fn() -> bool + Copy + 'static,
    click: impl Fn() + 'static,
) -> View {
    let title = title.into();
    control(title.clone(), click)
        .px(px(10.))
        .min_h(px(32.))
        .justify_center()
        .items_center()
        .flex_shrink_0()
        .bg(move || if selected() { tint() } else { inset() })
        .hover(|s| s.bg(hover()))
        .child(
            label(title)
                .font_weight(FontWeight::MEDIUM)
                .text_color(move || if selected() { accent() } else { muted() }),
        )
}

pub fn toggle(
    title: &'static str,
    enabled: impl Fn() -> bool + Copy + 'static,
    click: impl Fn() + 'static,
) -> View {
    control(title, click)
        .flex_row()
        .items_center()
        .gap(px(8.))
        .min_h(px(32.))
        .px(px(4.))
        .child(
            secondary(move || if enabled() { "已开启" } else { "已关闭" })
                .text_color(move || if enabled() { good() } else { muted() }),
        )
        .child(
            view()
                .w(px(34.))
                .h(px(20.))
                .rounded(px(10.))
                .justify_center()
                .bg(move || if enabled() { primary() } else { muted() })
                .child(
                    view()
                        .size(px(14.))
                        .rounded(px(7.))
                        .bg(on_primary())
                        .ml(move || px(if enabled() { 17. } else { 3. })),
                ),
        )
}

pub fn setting(title: &'static str, detail: &'static str, action: impl IntoElement) -> View {
    row()
        .min_h(px(42.))
        .child(
            view()
                .flex_1()
                .gap(px(4.))
                .child(label(title).font_weight(FontWeight::MEDIUM))
                .child(when(move || !detail.is_empty(), move || secondary(detail))),
        )
        .child(action)
}

pub fn field(
    title: &'static str,
    placeholder: &'static str,
    value: Signal<String>,
    secure: bool,
) -> View {
    view()
        .gap(px(6.))
        .child(secondary(title))
        .child(input_box(title, placeholder, value, secure))
}

pub fn input_box(
    title: &'static str,
    placeholder: &'static str,
    value: Signal<String>,
    secure: bool,
) -> View {
    view()
        .min_h(px(38.))
        .px(px(10.))
        .rounded(px(9.))
        .bg(inset())
        .border_1()
        .border_color(border())
        .focus_within(|s| s.border_color(accent()))
        .justify_center()
        .child(
            input()
                .label(title)
                .h(px(28.))
                .w_full()
                .text_size(px(13.))
                .text_color(ink())
                .placeholder(placeholder)
                .placeholder_color(|| if dark() { muted().dark } else { muted().light })
                .masked(secure)
                .value(move || value.get())
                .on_change(move |s: &str| value.set(s.to_owned())),
        )
}

pub fn area(title: &'static str, placeholder: &'static str, value: Signal<String>) -> View {
    view()
        .flex_1()
        .min_h(px(140.))
        .p_3()
        .rounded(px(10.))
        .bg(inset())
        .border_1()
        .border_color(border())
        .focus_within(|s| s.border_color(accent()))
        .child(
            input()
                .label(title)
                .multiline(true)
                .flex_1()
                .w_full()
                .font_family("monospace")
                .text_size(px(13.))
                .text_color(ink())
                .placeholder(placeholder)
                .placeholder_color(|| if dark() { muted().dark } else { muted().light })
                .value(move || value.get())
                .on_change(move |s: &str| value.set(s.to_owned())),
        )
}
pub fn empty(title: &'static str, detail: &'static str) -> View {
    view()
        .flex_1()
        .min_h(px(152.))
        .justify_center()
        .items_center()
        .gap(px(9.))
        .child(heading(title))
        .child(secondary(detail))
}

pub fn icon(path: &str, size: f32, color: impl IntoReactive<AdaptiveColor>) -> Svg {
    let xml = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round"><path d="{path}"/></svg>"#
    );
    svg(ImageSrc::svg_markup(&xml))
        .size(px(size))
        .text_color(color)
}

pub fn logo(tray: bool) -> ImageSrc {
    if tray && cfg!(target_os = "macos") {
        // AppKit tints vector menu-bar templates for the active wallpaper.
        return ImageSrc::svg_markup(include_str!("../../assets/tray.svg"));
    }
    let encoded: &[u8] = include_bytes!("../../../resources/icon.png");
    let size = if tray { 36 } else { 72 };
    let icon = ::image::load_from_memory(encoded)
        .expect("bundled Clash Party icon")
        .thumbnail_exact(size, size)
        .into_rgba8();
    ImageSrc::rgba(size, size, icon.into_raw())
}

pub fn dynamic_view(render: impl Fn() -> View + 'static) -> View {
    view().child(dynamic(render))
}
