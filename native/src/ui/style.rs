use super::transitions::{self, RESPONSE};
use nsh_base::input;
use nsh_core::{AccessibilityState, Checked, element::ImageSrc, prelude::*};

macro_rules! colors {
    ($($name:ident:$key:literal,$light:literal,$dark:literal);* $(;)?) => {
        #[derive(Clone, Copy)]
        pub(super) struct Palette {
            $(pub $name: AdaptiveColor,)*
        }

        impl Palette {
            pub(super) fn classic() -> Self {
                Self { $($name: AdaptiveColor::new(rgba($light),rgba($dark)),)* }
            }
            pub(super) fn tokens(self, radius: f32) -> nsh_core::element::Tokens {
                let mut tokens = nsh_base::Theme::default().into_tokens();
                $(tokens.set_color($key, self.$name);)*
                tokens.set_number("radius", radius);
                tokens.set_color("card-foreground", self.ink);
                tokens.set_color("popover", self.surface);
                tokens.set_color("popover-foreground", self.ink);
                tokens.set_color("secondary-foreground", self.ink);
                tokens.set_color("sidebar-accent-foreground", self.rail_accent);
                tokens
            }
        }

        $(pub fn $name() -> AdaptiveColor {
            nsh_base::theme().color($key).unwrap_or_else(|| AdaptiveColor::new(rgba($light), rgba($dark)))
        })*
    }
}

colors! {
    canvas:"background",0xf7f6f4ff,0x19171fff;
    surface:"card",0xffffffff,0x24212bff;
    inset:"muted",0xf1efeeff,0x302d37ff;
    hover:"secondary",0xeae7e7ff,0x3a3643ff;
    border:"border",0xe4e0e1ff,0x393440ff;
    outline:"input",0xd9d4d6ff,0x4b4654ff;
    ink:"foreground",0x261f2aff,0xf7f3f7ff;
    muted:"muted-foreground",0x68606cff,0xbcb5c5ff;
    primary:"primary",0xb6480cff,0xffad71ff;
    accent:"accent-foreground",0x9f3d0aff,0xffbc86ff;
    on_primary:"primary-foreground",0xffffffff,0x331f16ff;
    tint:"accent",0xffeadcff,0x443029ff;
    selected_edge:"ring",0xcc5b20ff,0xf69a5cff;
    switch_off:"switch-off",0x7c7482ff,0x89808fff;
    thumb:"thumb",0xffffffff,0xffffffff;
    good:"positive",0x006a5aff,0x6bd9bcff;
    ok_bg:"positive-bg",0xe1f4edff,0x163a35ff;
    danger:"destructive",0xb0254aff,0xff96acff;
    danger_bg:"destructive-bg",0xffebefff,0x492031ff;
    rail:"sidebar",0x282332ff,0x15131aff;
    rail_ink:"sidebar-foreground",0xf9f5fcff,0xf9f5fcff;
    rail_muted:"sidebar-muted",0xc0b8ccff,0xbab3c6ff;
    rail_inset:"sidebar-inset",0x383142ff,0x262330ff;
    rail_line:"sidebar-border",0x494053ff,0x342f3eff;
    rail_accent:"sidebar-primary",0xffb575ff,0xffb575ff;
    rail_selected:"sidebar-accent",0x543a36ff,0x412f2eff;
    rail_off:"sidebar-off",0x807887ff,0x756d81ff;
    scrim:"scrim",0x1f152755,0x08050e9c;
    download:"chart-1",0x006a5aff,0x6bd9bcff;
    upload:"chart-2",0x9f3d0aff,0xffbc86ff;
}

pub fn resolved(tone: AdaptiveColor) -> Hsla {
    if dark() { tone.dark } else { tone.light }
}

pub fn gutter() -> Points {
    px((window().width.0 * 0.022).clamp(16., 34.))
}

pub fn divider() -> View {
    view().w(px(1.)).h(px(16.)).bg(border()).flex_shrink_0()
}

pub fn dot(tone: impl IntoReactive<AdaptiveColor>) -> View {
    view()
        .size(px(7.))
        .rounded(px(4.))
        .bg(tone)
        .flex_shrink_0()
        .transition_colors()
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
        .rounded(nsh_base::theme().radius)
        .border_1()
        .border_color(border())
        .p(px(16.))
        .gap(px(12.))
        .flex_shrink_0()
}
pub fn emblem(path: &'static str, highlighted: bool) -> View {
    view()
        .size(px(38.))
        .rounded(px(10.))
        .items_center()
        .justify_center()
        .bg(if highlighted { tint() } else { inset() })
        .child(icon(
            path,
            19.,
            if highlighted { accent() } else { muted() },
        ))
}

pub fn section(title: &'static str) -> View {
    card().gap(px(10.)).child(
        row()
            .border_b_1()
            .border_color(border())
            .pb(px(12.))
            .child(heading(title)),
    )
}
pub fn stack() -> View {
    view().gap(px(14.)).pb_4().w_full()
}

fn fade_lengths(e: &ScrollEvent) -> (f32, f32) {
    let height = e.size.height.0;
    let range = e.content_size.height.0 - height;
    if height <= 0. || range <= 0.5 {
        return (0., 0.);
    }
    let limit = (height * 0.2).min(24.);
    let fade = |remaining: f32| {
        if remaining <= 0.5 {
            0.
        } else {
            remaining.min(limit) / height
        }
    };
    (fade(e.offset.y.0), fade(range - e.offset.y.0))
}

pub(super) trait ScrollFade: Scrollable + Styled {
    fn fade_edges(self) -> Self {
        self.fade_edges_with(element_ref())
    }

    fn fade_edges_with(self, target: ElementRef) -> Self {
        let edges = signal((0., 0.));
        // Unlike on_scroll, this also runs on initial layout, filtering and resizing.
        watch_scroll(move || target.node(), move |e| edges.set(fade_lengths(e)));
        self.element_ref(&target).mask_linear(deg(180.), move || {
            let (top, bottom) = edges.get();
            if top == 0. && bottom == 0. {
                return Vec::<ColorStop>::new();
            }
            let mut stops = Vec::with_capacity(4);
            if top > 0. {
                stops.push((transparent_black(), percentage(0.)).into());
            }
            stops.push((black(), percentage(top)).into());
            stops.push((black(), percentage(1. - bottom)).into());
            if bottom > 0. {
                stops.push((transparent_black(), percentage(1.)).into());
            }
            stops
        })
    }
}

impl ScrollFade for Scroll {}
impl ScrollFade for List {}

#[test]
fn fade_only_edges_with_more_content() {
    let edges = |height, content, offset| {
        fade_lengths(&ScrollEvent {
            size: size(px(320.), px(height)),
            content_size: size(px(320.), px(content)),
            offset: point(px(0.), px(offset)),
            ..Default::default()
        })
    };
    assert_eq!(edges(200., 500., 0.), (0., 0.12));
    assert_eq!(edges(200., 500., 100.), (0.12, 0.12));
    assert_eq!(edges(200., 500., 300.), (0.12, 0.));
    assert_eq!(edges(200., 500., 295.), (0.12, 0.025));
    assert_eq!(edges(200., 100., 100.), (0., 0.));
    assert_eq!(edges(500., 500., 0.), (0., 0.));
    assert_eq!(edges(50., 500., -5.), (0., 0.2));
}

pub fn scrolled(v: impl IntoElement) -> View {
    view()
        .flex_1()
        .child(scroll().fade_edges().flex_1().child(v))
}

pub fn selected_state(selected: bool) -> AccessibilityState {
    AccessibilityState {
        selected,
        ..Default::default()
    }
}

pub fn switch_state(on: bool) -> AccessibilityState {
    AccessibilityState {
        checked: Some(if on { Checked::True } else { Checked::False }),
        ..Default::default()
    }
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
        .rounded(px((nsh_base::theme().radius.0 * 0.67).min(12.)))
        .transition()
        .duration(RESPONSE)
        .ease_out()
        .focus_visible(|s| s.outline(px(2.)).outline_color(accent()))
        .active(|s| s.opacity(0.72))
        .disabled_style(|s| s.opacity(0.50))
        .on_press(click)
}
pub fn button(title: impl Into<String>, click: impl Fn() + 'static) -> View {
    let title = title.into();
    control(title.clone(), click)
        .px(px(11.))
        .active(|s| s.scale(button_scale))
        .min_h(px(34.))
        .py(px(5.))
        .bg(surface())
        .border_1()
        .border_color(outline())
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
        .active(|s| s.scale(button_scale))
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
        .active(|s| s.scale(button_scale))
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
fn button_scale() -> f32 {
    if reduce_motion() { 1. } else { 0.975 }
}

pub fn chip(
    title: impl Into<String>,
    selected: impl Fn() -> bool + Copy + 'static,
    click: impl Fn() + 'static,
) -> View {
    let title = title.into();
    control(title.clone(), click)
        .accessibility_state(move || selected_state(selected()))
        .px(px(10.))
        .min_h(px(32.))
        .justify_center()
        .items_center()
        .flex_shrink_0()
        .border_1()
        .border_color(move || {
            if selected() {
                selected_edge()
            } else {
                border()
            }
        })
        .bg(move || if selected() { tint() } else { surface() })
        .hover(|s| s.bg(hover()))
        .child(
            label(title)
                .font_weight(FontWeight::MEDIUM)
                .transition_colors()
                .duration(RESPONSE)
                .ease_out()
                .text_color(move || if selected() { accent() } else { muted() }),
        )
}

pub fn switch_track(
    enabled: impl Fn() -> bool + Copy + 'static,
    (width, height, diameter): (f32, f32, f32),
    on: AdaptiveColor,
    off: AdaptiveColor,
    on_thumb: AdaptiveColor,
) -> View {
    view()
        .w(px(width))
        .h(px(height))
        .rounded(px(height / 2.))
        .justify_center()
        .bg(move || if enabled() { on } else { off })
        .transition_colors()
        .duration(165.)
        .ease_out()
        .child(
            view()
                .size(px(diameter))
                .rounded(px(diameter / 2.))
                .bg(move || if enabled() { on_thumb } else { thumb() })
                .ml(px((height - diameter) / 2.))
                .translate_x(move || px(if enabled() { width - height } else { 0. }))
                .transition()
                .duration(185.)
                .ease_bezier(0.22, 0.75, 0.23, 1.),
        )
}

pub fn toggle(
    title: &'static str,
    enabled: impl Fn() -> bool + Copy + 'static,
    click: impl Fn() + 'static,
) -> View {
    toggle_with_progress(title, enabled, click, || "")
}

pub fn labeled_toggle(
    title: &'static str,
    enabled: impl Fn() -> bool + Copy + 'static,
    click: impl Fn() + 'static,
) -> View {
    toggle_with_label(title, enabled, click, move || title)
}

pub fn network_toggle(s: super::State, page: super::Page, title: &'static str) -> View {
    toggle_with_progress(
        title,
        move || s.switch_on(page),
        move || s.toggle_switch(page),
        move || s.feedback.switch_progress(page),
    )
    .disabled(move || s.feedback.switches_locked())
}

fn toggle_with_progress(
    title: &'static str,
    enabled: impl Fn() -> bool + Copy + 'static,
    click: impl Fn() + 'static,
    progress: impl Fn() -> &'static str + 'static,
) -> View {
    toggle_with_label(title, enabled, click, move || match progress() {
        "" if enabled() => "已开启",
        "" => "已关闭",
        text => text,
    })
}

fn toggle_with_label(
    title: &'static str,
    enabled: impl Fn() -> bool + Copy + 'static,
    click: impl Fn() + 'static,
    label: impl Fn() -> &'static str + 'static,
) -> View {
    control(title, click)
        .role(AccessibilityRole::Switch)
        .accessibility_state(move || switch_state(enabled()))
        .flex_row()
        .items_center()
        .gap(px(8.))
        .min_h(px(32.))
        .px(px(4.))
        .child(
            secondary(label)
                .transition_colors()
                .text_color(move || if enabled() { good() } else { muted() }),
        )
        .child(switch_track(
            enabled,
            (34., 20., 14.),
            primary(),
            switch_off(),
            on_primary(),
        ))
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
    text_field(title, placeholder, value, secure, false)
}

pub fn text_field(
    title: &'static str,
    placeholder: &'static str,
    value: Signal<String>,
    secure: bool,
    auto_focus: bool,
) -> View {
    view()
        .min_h(px(38.))
        .px(px(10.))
        .rounded(px(8.))
        .bg(canvas())
        .border_1()
        .border_color(outline())
        .transition_colors()
        .duration(RESPONSE)
        .ease_out()
        .focus_within(|s| s.border_color(accent()))
        .justify_center()
        .child(
            input()
                .label(title)
                .auto_focus(auto_focus)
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
        .transition_colors()
        .duration(RESPONSE)
        .ease_out()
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
    if tray {
        #[cfg(target_os = "linux")]
        {
            let (width, height, pixels) = linux_tray_pixels();
            return ImageSrc::rgba(width, height, pixels);
        }
        #[cfg(not(target_os = "linux"))]
        return ImageSrc::svg_markup(include_str!("../../assets/tray.svg"));
    }
    let encoded: &[u8] = include_bytes!("../../assets/tray.png");
    let size = 72;
    let icon = ::image::load_from_memory(encoded)
        .expect("bundled Clash Club icon")
        .thumbnail_exact(size, size)
        .into_rgba8();
    ImageSrc::rgba(size, size, icon.into_raw())
}

#[cfg(any(target_os = "linux", test))]
fn linux_tray_pixels() -> (u32, u32, Vec<u8>) {
    // StatusNotifier panels don't publish their background color and can use
    // a different theme from the desktop portal. Send a bitmap so the tray
    // keeps its intended fill instead of gaining a platform-generated outline.
    let svg = include_str!("../../assets/tray.svg")
        .replace("viewBox=\"0 0 64 64\"", "viewBox=\"-3 -3 70 70\"")
        .replace("fill=\"black\"", "fill=\"white\"");
    let mut raster = nsh_core::svg::rasterize(svg.as_bytes(), 64).expect("bundled tray SVG");
    // The SVG renderer returns premultiplied RGBA; ImageSrc expects straight RGBA.
    for pixel in raster.pixels.as_chunks_mut::<4>().0 {
        let alpha = u16::from(pixel[3]);
        if alpha != 0 && alpha != 255 {
            for channel in &mut pixel[..3] {
                *channel = ((u16::from(*channel) * 255 + alpha / 2) / alpha).min(255) as u8;
            }
        }
    }
    (raster.width, raster.height, raster.pixels)
}

#[cfg(test)]
#[test]
fn linux_tray_has_opaque_pixels_without_outline() {
    let (width, height, pixels) = linux_tray_pixels();
    assert_eq!((width, height), (64, 64));
    let image = ::image::RgbaImage::from_raw(width, height, pixels).unwrap();
    for side in [16, 24, 32] {
        let thumbnail = ::image::imageops::thumbnail(&image, side, side);
        assert!(thumbnail.pixels().any(|p| p[3] == 0));
        // The icon has visible fill pixels and transparent background pixels.
        assert!(
            thumbnail
                .pixels()
                .any(|p| u32::from(p[0]) * u32::from(p[3]) > 128 * 255)
        );
    }
}

pub fn dynamic_view(render: impl Fn() -> View + 'static) -> View {
    view().child(dynamic(render))
}

pub const CLOSE_ICON: &str = "M6 6l12 12M6 18L18 6";
pub const REFRESH_ICON: &str = "M20 10a8 8 0 1 0 0 4M20 4v6h-6";
pub const SEARCH_ICON: &str = "M16 16l5 5M3 10a7 7 0 1 0 14 0 7 7 0 1 0-14 0";
pub const TEST_ICON: &str = "M3 18a10 10 0 1 1 18 0H3zM12 15l5-7M7 11l1 1M12 7v1";

pub fn icon_button(
    title: impl Into<String>,
    path: &'static str,
    color: impl IntoReactive<AdaptiveColor>,
    click: impl Fn() + 'static,
) -> View {
    icon_control(title, click).child(icon(path, 16., color).transition_colors())
}

pub fn icon_control(title: impl Into<String>, click: impl Fn() + 'static) -> View {
    control(title, click)
        .size(px(28.))
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .active(|s| s.scale(|| if reduce_motion() { 1_f32 } else { 0.92 }))
        .hover(|h| h.bg(hover()))
}

pub fn disclosure(
    title: impl Into<String>,
    expanded: impl Fn() -> bool + Copy + 'static,
    toggle: impl Fn() + 'static,
) -> View {
    let name = title.into();
    control(name.clone(), move || {
        transitions::disclosure();
        toggle();
    })
    .accessibility_state(move || AccessibilityState {
        expanded: Some(expanded()),
        ..Default::default()
    })
    .flex_row()
    .items_center()
    .justify_center()
    .gap(px(5.))
    .min_h(px(34.))
    .px(px(9.))
    .bg(move || if expanded() { tint() } else { inset() })
    .hover(|h| h.bg(hover()))
    .child(label(name))
    .child(
        icon("M6 9l6 6 6-6", 14., muted())
            .rotate(move || deg(if expanded() { 180. } else { 0. }))
            .transition_transform()
            .duration(185.)
            .ease_out(),
    )
}

pub fn spinner(solid: bool) -> View {
    view()
        .size(px(16.))
        .label("测速中")
        .animate_spin()
        .child(icon(
            "M21 12a9 9 0 1 1-9-9",
            16.,
            if solid { on_primary() } else { accent() },
        ))
}
