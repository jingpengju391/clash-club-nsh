use super::*;
use crate::themes::{Channel, Layer};
use nsh_core::canvas::CanvasGradient;
use std::f32::consts::TAU;

pub(super) fn label(style: &Plot) -> &'static str {
    match style {
        Plot::Lines => "双色折线",
        Plot::Pulse => "橙色等高线",
        Plot::Bars => "双列柱状图",
        Plot::Wave => "冰蓝波浪",
        Plot::Area => "下载速率",
        Plot::UploadArea => "上传速率",
        Plot::Sunset => "日落剪影",
        Plot::Matrix => "荧光点阵",
        Plot::Scope => "示波器",
        Plot::Orbit => "星轨连线",
        Plot::Ribbon => "渐变曲线",
        Plot::Mist => "青绿山峦",
        Plot::Custom(_) => "自定义图表",
    }
}

pub(in crate::ui) fn chart(s: State, series: impl Fn() -> Vec<(u64, u64)> + 'static) -> View {
    live(s.themes.current(|p| p.chart.clone()), series)
        .h(|| px(((window().height.0 - 600.) * 0.22 + 86.).clamp(86., 178.)))
}

pub(super) fn live(style: Plot, series: impl Fn() -> Vec<(u64, u64)> + 'static) -> View {
    let entrance = Entrance::meter();
    if matches!(style, Plot::Area | Plot::UploadArea) {
        let title = label(&style);
        return graph(
            style,
            [selected_edge(), upload(), border()],
            entrance,
            series,
        )
        .label(title);
    }
    graph(style, [download(), upload(), border()], entrance, series)
}

pub(super) fn thumbnail(style: Plot, p: Palette) -> View {
    graph(
        style,
        [p.download, p.upload, p.border],
        Entrance::NONE,
        || {
            let values = [
                4, 6, 5, 9, 15, 13, 11, 14, 10, 6, 8, 7, 10, 12, 19, 17, 20, 16, 15, 11, 9, 13, 12,
                14,
            ];
            values
                .iter()
                .enumerate()
                .map(|(i, &n)| (values[(i + 4) % values.len()] / 3, n))
                .collect()
        },
    )
    .flex_1()
}

fn graph(
    style: Plot,
    colors: [AdaptiveColor; 3],
    entrance: Entrance,
    series: impl Fn() -> Vec<(u64, u64)> + 'static,
) -> View {
    let size = signal((0f32, 0f32));
    view()
        .w_full()
        .overflow_hidden()
        .flex_shrink_0()
        .on_layout(move |b: &Bounds<Points>| size.set((b.size.width.0, b.size.height.0)))
        .child(
            nsh_core::element::canvas(move || {
                let (w, h) = size.get();
                if w < 2. || h < 10. {
                    return Painter::new();
                }
                paint(
                    entrance.chart(w, h),
                    &style,
                    colors.map(resolved),
                    &series(),
                    w,
                    h,
                )
            })
            .size_full(),
        )
}

fn disk(p: Painter, x: f32, y: f32, r: f32, color: Hsla) -> Painter {
    p.fill_color(color)
        .begin_path()
        .arc(x, y, r, 0., TAU)
        .fill()
}

fn backdrop(style: &Plot, mut p: Painter, colors: [Hsla; 3], w: f32, h: f32) -> Painter {
    let [down, up, grid] = colors;
    match style {
        Plot::Sunset => {
            let r = (h * 0.27).min(w * 0.14);
            p = disk(p, w * 0.74, h * 0.38, r, down.alpha(0.32));
            let x = w * 0.83;
            let y = h * 0.78;
            let k = r * 0.29;
            let color = up.alpha(0.85);
            p = disk(p, x, y, k, color);
            p = p
                .fill_color(color)
                .begin_path()
                .move_to(x - k, y - 2.5 * k)
                .line_to(x - 0.35 * k, y - 2. * k)
                .line_to(x + 0.35 * k, y - 2. * k)
                .line_to(x + k, y - 2.5 * k)
                .line_to(x + 0.85 * k, y - 0.85 * k)
                .line_to(x - 0.85 * k, y - 0.85 * k)
                .close_path()
                .fill()
                .begin_path()
                .stroke_color(color)
                .line_width((k * 0.43).max(1.))
                .move_to(x, y + 0.72 * k)
                .quadratic_curve_to(
                    point(px(x + 2.5 * k), px(y + 1.2 * k)),
                    point(px(x + 2.4 * k), px(y - k)),
                )
                .stroke();
        }
        Plot::Scope | Plot::Lines => {
            let steps = if *style == Plot::Scope { 6 } else { 3 };
            p = p.stroke_color(grid).line_width(1.).begin_path();
            for n in 0..=steps {
                let y = 4. + n as f32 * (h - 8.) / steps as f32;
                p = p.move_to(0., y).line_to(w, y);
            }
            if *style == Plot::Scope {
                for n in 1..16 {
                    let x = n as f32 * w / 16.;
                    p = p.move_to(x, 4.).line_to(x, h - 4.);
                }
            }
            p = p.stroke();
        }
        _ => {}
    }
    p
}

fn layer_path(
    layer: &Layer,
    data: &[(u64, u64)],
    max: f32,
    w: f32,
    h: f32,
) -> impl Iterator<Item = (f32, f32)> {
    let last = data.len().saturating_sub(1) as f32;
    layer.points.iter().map(move |&[x, y, scale]| {
        let (up, down) = data
            .get((x * last).round() as usize)
            .copied()
            .unwrap_or_default();
        let value = match layer.channel {
            Channel::Download => down,
            Channel::Upload => up,
            Channel::Grid => 0,
        };
        (x * w, (y + scale * (value as f32 / max)).clamp(0., 1.) * h)
    })
}

fn paint(
    painter: Painter,
    style: &Plot,
    colors: [Hsla; 3],
    data: &[(u64, u64)],
    w: f32,
    h: f32,
) -> Painter {
    let mut p = backdrop(style, painter, colors, w, h);
    let area = match style {
        Plot::Area => Some(0),
        Plot::UploadArea => Some(1),
        _ => None,
    };
    let max = data
        .iter()
        .map(|(up, down)| match area {
            Some(0) => down,
            Some(_) => up,
            None => up.max(down),
        })
        .copied()
        .max()
        .unwrap_or(1)
        .max(1) as f32;
    if let Plot::Custom(layers) = style {
        for layer in layers {
            let color = match layer.channel {
                Channel::Download => colors[0],
                Channel::Upload => colors[1],
                Channel::Grid => colors[2],
            };
            let color = color.alpha(color.a * layer.opacity);
            let mut path = layer_path(layer, data, max, w, h);
            let Some((x, y)) = path.next() else { continue };
            p = p.begin_path().move_to(x, y);
            for (x, y) in path {
                p = p.line_to(x, y);
            }
            p = match layer.width {
                Some(width) => p.stroke_color(color).line_width(width).stroke(),
                None => p.close_path().fill_color(color).fill(),
            };
        }
        return p;
    }
    let count = data.len().saturating_sub(1).max(1) as f32;
    let bottom = h - 4.;
    for channel in [1, 0] {
        if area.is_some_and(|selected| selected != channel) {
            continue;
        }
        let color = colors[channel];
        let height =
            |v: &(u64, u64)| (if channel == 0 { v.1 } else { v.0 }) as f32 / max * (h - 9.);
        if matches!(style, Plot::Bars | Plot::Matrix) {
            let stride = w / data.len().max(1) as f32;
            let width = (stride * 0.39).max(0.5);
            p = p.line_width(width).stroke_color(color).begin_path();
            if *style == Plot::Matrix {
                p = p.line_dash(&[px(2.5), px(1.8)]);
            }
            for (i, value) in data.iter().enumerate() {
                let x = (i as f32 + if channel == 0 { 0.27 } else { 0.73 }) * stride;
                p = p.move_to(x, bottom).line_to(x, bottom - height(value));
            }
            p = p.stroke();
            continue;
        }
        let layers = match style {
            Plot::Pulse => 8,
            Plot::Mist => 4,
            _ => 1,
        };
        for layer in (0..layers).rev() {
            let scale = 1. - 0.085 * layer as f32;
            let stroke = if layer == 0 { color } else { color.alpha(0.24) };
            p = p
                .begin_path()
                .stroke_color(stroke)
                .line_width(if layer == 0 { 2. } else { 0.8 });
            let mut last = (0., 0.);
            for (i, value) in data.iter().enumerate() {
                let x = i as f32 * w / count;
                let y = bottom - height(value) * scale;
                p = if i == 0 {
                    p.move_to(x, y)
                } else if area.is_some() {
                    // Monotone Hermite tangents pass through each sample without
                    // inventing negative traffic or peaks between readings.
                    let slope = |a: f32, b: f32| if a * b > 0. { 2. * a * b / (a + b) } else { 0. };
                    let delta = y - last.1;
                    let left = if i < 2 {
                        delta
                    } else {
                        slope(last.1 - (bottom - height(&data[i - 2])), delta)
                    };
                    let right = data
                        .get(i + 1)
                        .map_or(delta, |v| slope(delta, bottom - height(v) - y));
                    let dx = (x - last.0) / 3.;
                    p.bezier_curve_to(
                        point(px(last.0 + dx), px(last.1 + left / 3.)),
                        point(px(x - dx), px(y - right / 3.)),
                        point(px(x), px(y)),
                    )
                } else if matches!(style, Plot::Ribbon | Plot::Wave | Plot::Pulse) {
                    let mid = (last.0 + x) * 0.5;
                    p.bezier_curve_to(
                        point(px(mid), px(last.1)),
                        point(px(mid), px(y)),
                        point(px(x), px(y)),
                    )
                } else {
                    p.line_to(x, y)
                };
                last = (x, y);
            }
            p = p.stroke();
            if layer == 0 && data.len() > 1 && !matches!(style, Plot::Scope | Plot::Orbit) {
                let opacity = match style {
                    Plot::Area | Plot::UploadArea => 0.75,
                    Plot::Ribbon => 0.52,
                    Plot::Wave | Plot::Sunset | Plot::Mist => 0.32,
                    _ => 0.18,
                };
                let fill = CanvasGradient::linear(point(px(0.), px(0.)), point(px(0.), px(h)))
                    .add_color_stop(Percentage(0.), color.alpha(opacity))
                    .add_color_stop(Percentage(1.), color.alpha(0.01));
                p = p
                    .line_to(w, bottom)
                    .line_to(0., bottom)
                    .close_path()
                    .fill_style(fill)
                    .fill();
            }
            if *style == Plot::Orbit {
                for (i, v) in data.iter().enumerate().step_by((data.len() / 7).max(1)) {
                    let x = i as f32 * w / count;
                    let y = bottom - height(v);
                    p = disk(p, x, y, 6., color.alpha(0.18));
                    p = disk(p, x, y, 2.3, color);
                }
            }
        }
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_paths_bind_to_the_requested_channel_and_clip_to_the_chart() {
        let mut layer = Layer {
            channel: Channel::Download,
            points: vec![[0., 0.5, -1.], [0.5, 0.5, -1.], [1., 0.5, -1.]],
            width: Some(2.),
            opacity: 1.,
        };
        let data = [(0, 4), (1, 2), (4, 0)];
        let points = |l: &Layer| layer_path(l, &data, 4., 100., 40.).collect::<Vec<_>>();
        assert_eq!(points(&layer), [(0., 0.), (50., 0.), (100., 20.)]);
        layer.channel = Channel::Upload;
        assert_eq!(points(&layer), [(0., 20.), (50., 10.), (100., 0.)]);
        assert!(layer_path(&layer, &[], 1., 100., 40.).all(|(_, y)| y == 20.));
    }
}
