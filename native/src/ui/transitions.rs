use super::*;
use nsh_core::{LayoutAnimation, LayoutCurve, LayoutTransition, ModalAnimation};

const CURVE: LayoutCurve = LayoutCurve::Bezier([0.22, 0.75, 0.23, 1.]);
const EASING: Easing = Easing::Bezier(0.22, 0.75, 0.23, 1.);
const SLIDE: f32 = 205.;
pub(super) const RESPONSE: f32 = 125.;

// Keep the clock with the page, outside bindings that refresh live data or
// rebuild a responsive layout. NSH drives the transforms without relayout.
#[derive(Clone, Copy)]
pub(super) struct Entrance(Option<AnimatedValue>);

impl Entrance {
    pub const NONE: Self = Self(None);

    pub fn stage(index: usize) -> Self {
        Self::new(225., index.min(3) as f32 * 35.)
    }

    fn new(duration_ms: f32, delay_ms: f32) -> Self {
        Self((!untracked(reduce_motion)).then(|| {
            let progress = animated_value(0.);
            progress.timing_with(
                1.,
                Timing {
                    delay_ms,
                    ..Timing::new(duration_ms, EASING)
                },
            );
            progress
        }))
    }

    pub fn reveal(self, view: View, offset: f32) -> View {
        let Some(progress) = self.0 else { return view };
        let view = view.bind_opacity(&progress.interpolate(&[0., 1.], &[0.16, 1.]));
        if offset == 0. {
            view
        } else {
            view.bind_translate_y(&progress.interpolate(&[0., 1.], &[offset, 0.]))
        }
    }

    pub fn meter() -> Self {
        use_context::<Self>().unwrap_or_else(|| Self::stage(2))
    }

    pub fn fill(self, view: View) -> View {
        let Some(progress) = self.0 else { return view };
        view.origin_left()
            .bind_transform(nsh_core::TransformKind::ScaleX, &progress)
    }

    // Move the clip and counter-translate the chart so samples stay in place.
    // An animated Painter clip redraws every frame and switches NSH on macOS
    // to the much more expensive high-frequency canvas drawing path.
    pub fn chart(self, drawing: nsh_core::element::CanvasView) -> impl IntoElement {
        let Some(progress) = self.0 else {
            return drawing.into_element();
        };
        let width = animated_value(0.);
        let offset = progress.sub(1.).mul(&width);
        view()
            .size_full()
            .overflow_hidden()
            .on_layout(move |b: &Bounds<Points>| width.set(b.size.width.0))
            .bind_translate_x(&offset)
            .child(drawing.bind_translate_x(&offset.mul(-1.)))
            .into_element()
    }
}

pub(super) fn appear(view: View) -> View {
    Entrance::new(165., 0.).reveal(view, 4.)
}

pub(super) fn modal() -> ModalAnimation {
    if untracked(reduce_motion) {
        ModalAnimation::None
    } else {
        ModalAnimation::Fade
    }
}

pub(super) fn dialog_card() -> View {
    let card = card();
    let Some(progress) = Entrance::new(210., 0.).0 else {
        return card;
    };
    card.bind_translate_y(&progress.interpolate(&[0., 1.], &[10., 0.]))
}

// Follow the selected control's actual bounds. The foreground tracks the
// same curve in item units so intervening labels stay legible on long jumps.
#[derive(Clone, Copy)]
pub(super) struct Indicator(AnimatedValue);

impl Indicator {
    pub fn new() -> Self {
        Self(animated_value(-1.))
    }

    fn stops(center: f32) -> [f32; 4] {
        [center - 0.52, center - 0.36, center + 0.36, center + 0.52]
    }

    pub fn color(self, center: f32, normal: AdaptiveColor, active: AdaptiveColor) -> AnimatedNode {
        self.0
            .interpolate_colors(&Self::stops(center), &[normal, active, active, normal])
    }

    // SVG currentColor switches immediately on macOS. Crossfade the two
    // strokes in one decorative slot as the highlight passes over it.
    pub fn glyph(self, center: f32, path: &str) -> View {
        let stops = Self::stops(center);
        view()
            .size(px(18.))
            .accessibility_elements_hidden(true)
            .child(
                icon(path, 18., ink()).bind_opacity(&self.0.interpolate(&stops, &[1., 0., 0., 1.])),
            )
            .child(
                icon(path, 18., on_primary())
                    .absolute()
                    .bind_opacity(&self.0.interpolate(&stops, &[0., 1., 1., 0.])),
            )
    }

    pub fn background(
        self,
        selected: Memo<Option<usize>>,
        targets: impl AsRef<[ElementRef]> + 'static,
    ) -> View {
        let previous = std::cell::Cell::new(None);
        effect(move || {
            let target = selected.get();
            let from = previous.replace(target);
            let index = target.map_or(-1., |i| i as f32);
            if from.is_some() && target.is_some() && !reduce_motion() {
                self.0.timing(index, SLIDE, EASING);
            } else {
                self.0.set(index);
            }
        });
        view()
            .absolute()
            .pointer_events(PointerEvents::None)
            .accessibility_elements_hidden(true)
            .follow(move || selected.get().map(|i| targets.as_ref()[i]))
            .style_when(move || selected.get().is_none(), |v| v.hidden())
            .follow_transition(|| (!reduce_motion()).then_some(LayoutTransition::new(CURVE, SLIDE)))
    }
}

// Only opt into the next layout animation at an explicit disclosure action.
// Filtering, scrolling, latency batches and background updates stay immediate.
pub(super) fn disclosure() {
    if !untracked(reduce_motion) {
        animate_layout(LayoutAnimation {
            create: Some(LayoutTransition {
                delay_ms: 32.,
                ..LayoutTransition::new(LayoutCurve::EaseOut, 130.)
            }),
            update: Some(LayoutTransition::new(CURVE, 170.)),
            delete: None,
        });
    }
}
