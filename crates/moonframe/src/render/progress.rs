//! `ui.progress`: a native, stylable horizontal progress bar.
//!
//! Determinate values ease between updates with a critically-damped spring so
//! rapid updates (such as downloads) glide with continuous velocity and settle
//! cleanly with zero idle frames. Indeterminate (`busy = true` or `value =
//! nil`) paints a smooth sweeping pill inside the rounded track. Both live in a
//! keyed GPUI view so animation frames repaint only the bar, never the parent
//! app or Luau.

use {
    super::{
        Cx, Draw, Painter, Place,
        styling::{LookExt as _, StyleExt as _},
    },
    crate::{color::ThemeColor as _, zoom},
    gpui_kit::{
        base::LayoutDirection,
        component::{ActiveTheme as _, Theme},
        *,
    },
    moonframe_core::{
        Corners as StyleCorners, Gradient, Part, Progress, Resolved, Tone, TransitionKind,
    },
    std::time::{Duration, Instant},
};

/// Default bar height in logical pixels when neither the element nor style
/// specifies one.
const DEFAULT_HEIGHT: f32 = 4.0;
/// Default settle duration for a determinate spring (~99% settled in `6.6 / ω`).
const DEFAULT_SETTLE: Duration = Duration::from_millis(260);
/// Time for one full indeterminate sweep across the track.
const SWEEP_PERIOD: Duration = Duration::from_millis(1450);
/// Starting phase of a new indeterminate sweep so the pill is immediately
/// visible on frame 0 rather than starting off the left edge.
const INITIAL_SWEEP_PHASE: f32 = 0.30;
/// Maximum integration step per frame so a hitch or hidden window never
/// produces a jump.
const MAX_DT: f32 = 0.05;
/// Position and velocity thresholds below which the determinate spring snaps to
/// rest and stops scheduling frames.
const POSITION_EPS: f32 = 0.0005;
const VELOCITY_EPS: f32 = 0.002;
/// Static indeterminate pill `[start, end]` when motion is reduced or disabled.
const STATIC_INDETERMINATE: (f32, f32) = (0.30, 0.70);

/// Resolved paint for the progress indicator fill.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fill {
    Solid(Hsla),
    Gradient { angle: f32, from: Hsla, to: Hsla },
}

impl Fill {
    fn from_style(gradient: Option<Gradient>, color: Option<Hsla>, theme: &Theme) -> Self {
        if let Some(gradient) = gradient {
            return Self::Gradient {
                angle: gradient.angle,
                from: gradient.from.hsla(theme),
                to: gradient.to.hsla(theme),
            };
        }
        Self::Solid(color.unwrap_or(theme.primary))
    }

    fn background(self, alpha: f32) -> Background {
        match self {
            Self::Solid(color) => color.opacity(alpha).into(),
            Self::Gradient { angle, from, to } => linear_gradient(
                angle,
                linear_color_stop(from.opacity(alpha), 0.0),
                linear_color_stop(to.opacity(alpha), 1.0),
            ),
        }
    }

    /// Trailing-fade gradient for the sweeping indeterminate pill unless the
    /// stylesheet provided an explicit gradient of its own.
    fn sweep_background(self, rtl: bool, alpha: f32) -> Background {
        match self {
            Self::Solid(color) => {
                let angle = if rtl {
                    270.0
                } else {
                    90.0
                };
                linear_gradient(
                    angle,
                    linear_color_stop(color.opacity(0.42 * alpha), 0.0),
                    linear_color_stop(color.opacity(alpha), 1.0),
                )
            },
            Self::Gradient { .. } => self.background(alpha),
        }
    }
}

impl<'w> Draw<'w> for Progress {
    fn draw(&'w self, painter: &mut Painter<'w, '_>, place: &Place<'w>, cx: Cx) -> AnyElement {
        let mut look = painter.look(Part::Progress, &self.look, false, place);
        let theme = cx.theme();
        // `gradient` and `color` paint the fill, not the track box.
        let gradient = look.base.gradient.take();
        let explicit_color = look.base.color.take().map(|color| color.hsla(theme));
        let tone_color = self.tone.map(|tone| match tone {
            Tone::Normal => theme.primary,
            other => other.hsla(theme),
        });
        let fill = Fill::from_style(gradient, explicit_color.or(tone_color), theme);
        let track = look
            .base
            .background
            .take()
            .map_or_else(|| theme.muted_foreground.opacity(0.20), |c| c.hsla(theme));

        let sheet = painter.workspace.stylesheet();
        let animations_enabled =
            !painter.workspace.is_inert() && !sheet.scaled(Duration::from_millis(1)).is_zero();
        let settle = match look.base.transition {
            Some(transition)
                if transition.kind == TransitionKind::None || transition.duration.is_zero() =>
            {
                None
            },
            Some(transition) => {
                let scaled = sheet.scaled(transition.duration);
                (!scaled.is_zero()).then_some(scaled)
            },
            None => animations_enabled.then(|| sheet.scaled(DEFAULT_SETTLE)),
        };
        let sweep_period = animations_enabled
            .then(|| sheet.scaled(SWEEP_PERIOD))
            .filter(|period| !period.is_zero());

        let height = self.height.or(look.base.height).unwrap_or(DEFAULT_HEIGHT);
        let width = self.width.or(look.base.width);
        let busy = self.busy || self.value.is_none();
        let target = self.value.unwrap_or(0.0).clamp(0.0, 1.0);

        ProgressElement {
            key: SharedString::from(place.path.clone()),
            debug_class: self.look.class.first().cloned().unwrap_or_default(),
            look,
            track,
            fill,
            width,
            height,
            grow: self.grow,
            target,
            busy,
            settle,
            sweep_period,
        }
        .into_any_element()
    }
}

#[derive(IntoElement)]
struct ProgressElement {
    key: SharedString,
    debug_class: String,
    look: Resolved,
    track: Hsla,
    fill: Fill,
    width: Option<f32>,
    height: f32,
    grow: bool,
    target: f32,
    busy: bool,
    settle: Option<Duration>,
    sweep_period: Option<Duration>,
}

impl RenderOnce for ProgressElement {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let default_radius = if f32::from(cx.theme().radius) <= 0.0 {
            StyleCorners::all(0.0)
        } else {
            StyleCorners::all(self.height * 0.5)
        };
        let radius = self.look.base.radius.unwrap_or(default_radius);
        let now = crate::motion::now();

        let view = window.use_keyed_state(self.key.clone(), cx, |_, _| ProgressView {
            shown: self.target,
            target: self.target,
            velocity: 0.0,
            busy: self.busy,
            last: now,
            busy_since: now,
            fill: self.fill,
            radius,
            settle: self.settle,
            sweep_period: self.sweep_period,
        });

        view.update(cx, |view, cx| {
            let mut changed = false;
            let reduced = cx.reduce_motion();
            if (view.target - self.target).abs() > f32::EPSILON {
                // Advance the spring under the previous target up to `now`
                // before retargeting so per-frame updates keep moving smoothly
                // instead of discarding elapsed time.
                view.step(now, reduced);
                view.target = self.target;
                changed = true;
            }
            if view.busy != self.busy {
                view.busy = self.busy;
                view.last = now;
                if self.busy {
                    view.busy_since = now;
                } else {
                    // Leaving indeterminate into a known value: start cleanly
                    // at the target unless the target already moved before.
                    view.shown = self.target;
                    view.velocity = 0.0;
                }
                changed = true;
            }
            if view.fill != self.fill
                || view.radius != radius
                || view.settle != self.settle
                || view.sweep_period != self.sweep_period
            {
                view.fill = self.fill;
                view.radius = radius;
                view.settle = self.settle;
                view.sweep_period = self.sweep_period;
                changed = true;
            }
            if changed {
                cx.notify();
            }
        });

        let theme = cx.theme();
        let debug_class = self.debug_class;
        let mut frame = div()
            .id(self.key)
            .debug_selector(move || {
                if debug_class.is_empty() {
                    "progress".to_owned()
                } else {
                    debug_class.clone()
                }
            })
            .relative()
            .overflow_hidden()
            .bg(self.track)
            .cornered(radius)
            .look(&self.look, theme)
            .edges(self.look.base.border, &self.look.base, theme)
            .h(zoom::px(self.height));

        if let Some(width) = self.width {
            frame = frame.w(zoom::px(width)).flex_shrink_0();
        } else if self.grow {
            frame = frame.flex_1().min_w_0();
        } else {
            frame = frame.w_full();
        }

        frame.child(view)
    }
}

struct ProgressView {
    shown: f32,
    target: f32,
    velocity: f32,
    busy: bool,
    last: Instant,
    busy_since: Instant,
    fill: Fill,
    radius: StyleCorners,
    settle: Option<Duration>,
    sweep_period: Option<Duration>,
}

impl ProgressView {
    /// Advances the determinate critically-damped spring to `now` and returns
    /// whether another animation frame is needed.
    fn step(&mut self, now: Instant, reduced: bool) -> bool {
        if self.busy {
            return !reduced && self.sweep_period.is_some();
        }
        let Some(settle) = self.settle.filter(|_| !reduced) else {
            self.shown = self.target;
            self.velocity = 0.0;
            self.last = now;
            return false;
        };
        let dt = now
            .saturating_duration_since(self.last)
            .as_secs_f32()
            .min(MAX_DT);
        self.last = now;
        if dt > 0.0 {
            let (next, velocity) = spring_step(self.shown, self.velocity, self.target, settle, dt);
            self.shown = next;
            self.velocity = velocity;
        }
        if (self.shown - self.target).abs() < POSITION_EPS && self.velocity.abs() < VELOCITY_EPS {
            self.shown = self.target;
            self.velocity = 0.0;
            return false;
        }
        true
    }
}

impl Render for ProgressView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let now = crate::motion::now();
        let reduced = cx.reduce_motion();
        let moving = self.step(now, reduced);
        let busy = self.busy;
        let shown = self.shown;
        let fill = self.fill;
        let radius = self.radius;
        let rtl = LayoutDirection::global(cx).is_rtl();
        let sweep = if busy {
            match self.sweep_period.filter(|_| !reduced) {
                Some(period) => {
                    let elapsed = now.saturating_duration_since(self.busy_since).as_secs_f32();
                    let phase = (elapsed / period.as_secs_f32() + INITIAL_SWEEP_PHASE).fract();
                    Some(sweep_span(phase))
                },
                None => None,
            }
        } else {
            None
        };
        let weak = cx.entity().downgrade();

        canvas(
            |_, _, _| (),
            move |bounds, (), window, _| {
                paint_bar(bounds, busy, shown, sweep, fill, radius, rtl, window);
                if moving {
                    let weak = weak.clone();
                    window.on_next_frame(move |_, cx| {
                        let _ = weak.update(cx, |_, cx| cx.notify());
                    });
                }
            },
        )
        .size_full()
    }
}

/// Exact analytic step of a critically-damped spring (ζ = 1, zero overshoot)
/// converging 99% within `settle`.
fn spring_step(current: f32, velocity: f32, target: f32, settle: Duration, dt: f32) -> (f32, f32) {
    let settle_secs = settle.as_secs_f32().max(0.001);
    let omega = 6.6 / settle_secs;
    let delta = current - target;
    let decay = (-omega * dt).exp();
    let coeff = velocity + omega * delta;
    let next_delta = (delta + coeff * dt) * decay;
    let next_velocity = (velocity - omega * coeff * dt) * decay;
    ((target + next_delta).clamp(0.0, 1.0), next_velocity)
}

/// Smooth left-to-right sweeping interval `(start, end)` in normalized track
/// coordinates for `phase` in `[0, 1)`. The pill glides on a blended
/// smoothstep curve and subtly expands across the middle of the track.
fn sweep_span(phase: f32) -> (f32, f32) {
    let u = phase.rem_euclid(1.0);
    let smooth = u * u * (3.0 - 2.0 * u);
    let progress = 0.45 * u + 0.55 * smooth;
    let half = 0.14 + 0.08 * (std::f32::consts::PI * u).sin();
    let center = -0.14 + 1.28 * progress;
    (center - half, center + half)
}

fn quad_radii(corners: StyleCorners, height: f32) -> Corners<Pixels> {
    let limit = (height * 0.5).max(0.0);
    let clamp = |r: f32| zoom::px(r).min(px(limit));
    Corners {
        top_left: clamp(corners.top_left),
        top_right: clamp(corners.top_right),
        bottom_right: clamp(corners.bottom_right),
        bottom_left: clamp(corners.bottom_left),
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_bar(
    bounds: Bounds<Pixels>,
    busy: bool,
    shown: f32,
    sweep: Option<(f32, f32)>,
    paint: Fill,
    radius: StyleCorners,
    rtl: bool,
    window: &mut Window,
) {
    let width = f32::from(bounds.size.width);
    let height = f32::from(bounds.size.height);
    if width <= 0.0 || height <= 0.0 {
        return;
    }
    let radii = quad_radii(radius, height);
    let min_pill = height.min(width);
    window.with_content_mask(Some(ContentMask { bounds }), |window| {
        if busy {
            let (start, end, animated) = match sweep {
                Some((start, end)) => (start, end, true),
                None => (STATIC_INDETERMINATE.0, STATIC_INDETERMINATE.1, false),
            };
            let (raw_left, raw_right) = if rtl {
                (1.0 - end, 1.0 - start)
            } else {
                (start, end)
            };
            let left_frac = raw_left.clamp(0.0, 1.0);
            let right_frac = raw_right.clamp(0.0, 1.0);
            let raw_span = (right_frac - left_frac) * width;
            if raw_span <= 0.0 {
                return;
            }
            let (left, span, alpha) = if raw_span < min_pill {
                let left = if right_frac >= 1.0 {
                    width - min_pill
                } else {
                    (left_frac * width).min(width - min_pill)
                };
                (left, min_pill, (raw_span / min_pill).clamp(0.0, 1.0))
            } else {
                (left_frac * width, raw_span, 1.0)
            };
            let background = if animated {
                paint.sweep_background(rtl, alpha)
            } else {
                paint.background(alpha)
            };
            let rect = Bounds::new(
                point(bounds.origin.x + px(left), bounds.origin.y),
                size(px(span), bounds.size.height),
            );
            window.paint_quad(fill(rect, background).corner_radii(radii));
            return;
        }

        if shown <= 0.0 {
            return;
        }
        let raw_w = (shown * width).clamp(0.0, width);
        let (draw_w, alpha) = if raw_w < min_pill {
            (min_pill, (raw_w / min_pill).clamp(0.0, 1.0))
        } else {
            (raw_w, 1.0)
        };
        let x = if rtl {
            bounds.origin.x + px(width - draw_w)
        } else {
            bounds.origin.x
        };
        let rect = Bounds::new(
            point(x, bounds.origin.y),
            size(px(draw_w), bounds.size.height),
        );
        window.paint_quad(fill(rect, paint.background(alpha)).corner_radii(radii));
    });
}

#[cfg(test)]
mod tests {
    use {
        super::{
            Fill, INITIAL_SWEEP_PHASE, POSITION_EPS, ProgressView, StyleCorners, spring_step,
            sweep_span,
        },
        gpui_kit::Hsla,
        std::time::{Duration, Instant},
    };

    #[test]
    fn frequent_retargeting_keeps_advancing_smoothly() {
        let start = Instant::now();
        let settle = Duration::from_millis(260);
        let mut view = ProgressView {
            shown: 0.0,
            target: 0.0,
            velocity: 0.0,
            busy: false,
            last: start,
            busy_since: start,
            fill: Fill::Solid(Hsla::default()),
            radius: StyleCorners::all(2.0),
            settle: Some(settle),
            sweep_period: None,
        };
        let mut now = start;
        for step in 1..=100 {
            now += Duration::from_millis(16);
            // Mirrors `ProgressElement::render`: advance under the prior target
            // before setting the new one, then render at the same timestamp.
            view.step(now, false);
            view.target = step as f32 / 100.0;
            view.step(now, false);
        }
        assert!(
            view.shown > 0.85,
            "frequent updates must advance smoothly instead of stalling: {}",
            view.shown
        );
    }

    #[test]
    fn critically_damped_spring_converges_without_overshoot() {
        let settle = Duration::from_millis(260);
        let dt = 1.0 / 120.0;
        let mut shown = 0.0;
        let mut velocity = 0.0;
        for _ in 0..120 {
            let (next, next_v) = spring_step(shown, velocity, 0.75, settle, dt);
            assert!(next >= shown - 1e-6, "monotone approach: {shown} -> {next}");
            assert!(next <= 0.75 + 1e-5, "must not overshoot target: {next}");
            shown = next;
            velocity = next_v;
        }
        assert!(
            (shown - 0.75).abs() < POSITION_EPS,
            "should settle at target: {shown}"
        );
    }

    #[test]
    fn sweep_span_is_visible_at_initial_phase_and_crosses_track() {
        let (start, end) = sweep_span(INITIAL_SWEEP_PHASE);
        assert!(end > start && end > 0.0 && start < 1.0, "{start}..{end}");
        let (mid_start, mid_end) = sweep_span(0.5);
        assert!(
            (mid_start - 0.28).abs() < 0.02 && (mid_end - 0.72).abs() < 0.02,
            "centered at mid-cycle: {mid_start}..{mid_end}"
        );
        let (_, before_entry) = sweep_span(0.0);
        let (after_exit, _) = sweep_span(0.9999);
        assert!(before_entry <= 0.01, "starts off left edge: {before_entry}");
        assert!(after_exit >= 0.99, "exits past right edge: {after_exit}");
    }
}
