use super::*;
use crate::themes::Widget;

fn bar(width: f32, height: f32, color: AdaptiveColor) -> View {
    view().w(px(width)).h(px(height)).bg(color).rounded(px(2.))
}

// Illustrate the frame rather than mounting actual controls or live streams
// in a tile. Only the full-window preview binds to application data.
pub(super) fn thumbnail(plugin: &Plugin, p: Palette) -> View {
    if let Some(cover) = &plugin.cover {
        return view().relative().overflow_hidden().child(
            image(nsh_core::element::ImageSrc::from(cover.uri()))
                .absolute()
                .size_full()
                .object_fit(nsh_core::ResizeMode::Cover),
        );
    }
    let graph = plot::thumbnail(plugin.chart.clone(), p);
    let Some(shell) = &plugin.shell else {
        return row()
            .h(px(88.))
            .gap(px(0.))
            .items_stretch()
            .child(dock(p, 34.))
            .child(
                view()
                    .flex_1()
                    .min_w(px(0.))
                    .p(px(10.))
                    .gap(px(6.))
                    .child(
                        row()
                            .gap(px(5.))
                            .child(bar(35., 6., p.ink))
                            .child(spacer())
                            .child(dot(p.primary))
                            .child(dot(p.upload)),
                    )
                    .child(graph),
            );
    };
    let is_split = matches!(shell.wide.body, Widget::Row { .. });
    let top = row()
        .bg(p.surface)
        .h(px(22.))
        .gap(px(5.))
        .px(px(8.))
        .child(dot(p.primary))
        .child(bar(28., 4., p.ink))
        .child(spacer())
        .children(
            (0..shell.wide.top.len().min(6))
                .map(|i| bar(13., 4., if i == 0 { p.primary } else { p.outline })),
        )
        .child(spacer())
        .child(dot(p.muted));
    let panorama = plugin.layouts.as_ref().and_then(|layouts| {
        layouts.wide.iter().find_map(|w| {
            if let Widget::Banner { artwork, .. } = w {
                Some(*artwork)
            } else {
                None
            }
        })
    });
    let content = if let Some(artwork) = panorama {
        view()
            .flex_1()
            .child(
                view()
                    .relative()
                    .h(px(78.))
                    .overflow_hidden()
                    .child(
                        image(displays::art(artwork, true))
                            .absolute()
                            .size_full()
                            .object_right(),
                    )
                    .child(
                        view()
                            .p(px(9.))
                            .gap(px(6.))
                            .child(bar(44., 7., p.ink.light.into()))
                            .child(bar(26., 6., p.primary.light.into()))
                            .child(bar(56., 3., p.muted.light.into()))
                            .child(bar(56., 3., p.muted.light.into())),
                    ),
            )
            .child(
                row().flex_1().items_stretch().p(px(7.)).child(graph).child(
                    view()
                        .w(relative(0.38))
                        .justify_between()
                        .child(bar(49., 4., p.selected_edge))
                        .child(bar(68., 5., p.tint))
                        .child(bar(55., 4., p.border)),
                ),
            )
    } else if is_split {
        row()
            .flex_1()
            .gap(px(0.))
            .items_stretch()
            .child(dock(p, 22.))
            .child(
                view()
                    .flex_1()
                    .p(px(10.))
                    .gap(px(9.))
                    .child(
                        row()
                            .child(bar(44., 10., p.ink))
                            .child(spacer())
                            .child(bar(23., 6., p.upload)),
                    )
                    .child(graph)
                    .child(row().children((0..3).map(|_| bar(20., 4., p.muted)))),
            )
            .child(
                view()
                    .bg(p.surface)
                    .w(px(56.))
                    .p(px(7.))
                    .gap(px(8.))
                    .child(bar(36., 6., p.primary))
                    .children((0..2).map(|_| {
                        row()
                            .gap(px(3.))
                            .child(bar(24., 4., p.muted))
                            .child(spacer())
                            .child(dot(p.primary))
                    }))
                    .child(bar(41., 18., p.inset)),
            )
    } else {
        view()
            .flex_1()
            .p(px(10.))
            .gap(px(8.))
            .child(
                row()
                    .bg(p.surface)
                    .flex_1()
                    .items_stretch()
                    .p(px(8.))
                    .rounded(px(5.))
                    .child(
                        view()
                            .gap(px(7.))
                            .justify_center()
                            .child(bar(27., 4., p.download))
                            .child(bar(56., 13., p.ink))
                            .child(bar(22., 5., p.upload)),
                    )
                    .child(graph),
            )
            .child(row().h(px(29.)).gap(px(6.)).items_stretch().children(
                [p.rail, p.surface, p.surface].map(|bg| {
                    view()
                        .flex_1()
                        .rounded(px(4.))
                        .bg(bg)
                        .p(px(6.))
                        .gap(px(6.))
                        .child(bar(25., 4., p.primary))
                        .child(bar(39., 3., p.muted))
                }),
            ))
    };
    view().h(px(146.)).child(top).child(content)
}

fn dock(p: Palette, width: f32) -> View {
    view()
        .w(px(width))
        .bg(p.rail)
        .items_center()
        .pt(px(12.))
        .gap(px(8.))
        .child(dot(p.rail_accent))
        .children((0..3).map(|_| bar(width * 0.43, 3., p.rail_muted)))
}
