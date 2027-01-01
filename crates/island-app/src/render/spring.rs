use std::cell::Cell;
use std::time::Duration;

use windows::Foundation::TimeSpan;
use windows::UI::Composition::{CompositionObject, Compositor};
use windows::core::{HSTRING, Interface, Result, h};
use windows_numerics::{Vector2, Vector3};

thread_local! { static REDUCED_MOTION: Cell<bool> = const { Cell::new(false) }; }

pub fn set_reduced_motion(reduced: bool) {
    REDUCED_MOTION.with(|value| value.set(reduced));
}
pub fn reduced_motion() -> bool {
    REDUCED_MOTION.with(Cell::get)
}
const INSTANT: Duration = Duration::from_millis(1);

#[derive(Clone, Copy)]
pub struct Spring {
    pub damping: f32,
    pub period: Duration,
}

/// Slight overshoot, used for everything that appears or grows.
pub const LIVELY: Spring = Spring {
    damping: 0.8,
    period: Duration::from_millis(50),
};
/// Barely any overshoot. A pill getting smaller should settle, not bounce.
pub const SOFT: Spring = Spring {
    damping: 0.92,
    period: Duration::from_millis(45),
};
/// No overshoot, used on the way out.
pub const CALM: Spring = Spring {
    damping: 1.0,
    period: Duration::from_millis(52),
};

/// A spring as SwiftUI and Motion describe one: how long it seems to take, and
/// how much it bounces, from 0 for none towards 1. The formula is Motion's (MIT,
/// https://github.com/motiondivision/motion).
pub fn perceived(seconds: f32, bounce: f32) -> Spring {
    let rate = std::f32::consts::TAU / (seconds * 1.2);
    Spring {
        damping: 1.0 - bounce,
        period: Duration::from_secs_f32(1.0 / rate),
    }
}

/// On liquid glass, whose pill the compositor and the glass thread both move.
pub fn glass_grows() -> Spring {
    perceived(0.22, 0.20)
}
pub fn glass_shrinks() -> Spring {
    perceived(0.22, 0.10)
}

/// Height lags width a little, which makes a change of shape read as one soft
/// motion rather than a rectangle being resized.
pub fn trailing(spring: Spring) -> Spring {
    Spring {
        period: spring.period.mul_f32(1.18),
        ..spring
    }
}

/// Hands a Vector2 property to the system compositor. Nothing runs in this
/// process until the next change, so an animation costs no per-frame work here.
pub fn spring_vector2(
    compositor: &Compositor,
    target: &impl Interface,
    property: &HSTRING,
    (x, y): (f32, f32),
    spring: Spring,
) -> Result<()> {
    if reduced_motion() {
        let animation = compositor.CreateVector2KeyFrameAnimation()?;
        animation.InsertKeyFrame(1.0, Vector2 { X: x, Y: y })?;
        animation.SetDuration(TimeSpan::from(INSTANT))?;
        return target
            .cast::<CompositionObject>()?
            .StartAnimation(property, &animation);
    }
    let animation = compositor.CreateSpringVector2Animation()?;
    animation.SetDampingRatio(spring.damping)?;
    animation.SetPeriod(TimeSpan::from(spring.period))?;
    animation
        .InitialValueExpressions()?
        .Insert(h!("FinalValue"), &format!("Vector2({x}, {y})").into())?;
    target
        .cast::<CompositionObject>()?
        .StartAnimation(property, &animation)
}

pub fn spring_vector3(
    compositor: &Compositor,
    target: &impl Interface,
    property: &HSTRING,
    to: (f32, f32, f32),
    spring: Spring,
) -> Result<()> {
    spring_vector3_from(compositor, target, property, None, to, spring)
}

/// Like [`spring_vector3`], from a given value. It takes over from an animation
/// that still runs. Stopping that one and setting the value does not work: the
/// value it was stopped at can win.
pub fn spring_vector3_from(
    compositor: &Compositor,
    target: &impl Interface,
    property: &HSTRING,
    from: Option<Vector3>,
    (x, y, z): (f32, f32, f32),
    spring: Spring,
) -> Result<()> {
    if reduced_motion() {
        let animation = compositor.CreateVector3KeyFrameAnimation()?;
        animation.InsertKeyFrame(1.0, Vector3 { X: x, Y: y, Z: z })?;
        animation.SetDuration(TimeSpan::from(INSTANT))?;
        return target
            .cast::<CompositionObject>()?
            .StartAnimation(property, &animation);
    }
    let animation = compositor.CreateSpringVector3Animation()?;
    if let Some(Vector3 { X, Y, Z }) = from {
        animation.InitialValueExpressions()?.Insert(
            h!("InitialValue"),
            &format!("Vector3({X}, {Y}, {Z})").into(),
        )?;
    }
    animation.SetDampingRatio(spring.damping)?;
    animation.SetPeriod(TimeSpan::from(spring.period))?;
    animation
        .InitialValueExpressions()?
        .Insert(h!("FinalValue"), &format!("Vector3({x}, {y}, {z})").into())?;
    target
        .cast::<CompositionObject>()?
        .StartAnimation(property, &animation)
}

pub fn spring_scalar(
    compositor: &Compositor,
    target: &impl Interface,
    property: &HSTRING,
    value: f32,
    spring: Spring,
) -> Result<()> {
    if reduced_motion() {
        let animation = compositor.CreateScalarKeyFrameAnimation()?;
        animation.InsertKeyFrame(1.0, value)?;
        animation.SetDuration(TimeSpan::from(INSTANT))?;
        return target
            .cast::<CompositionObject>()?
            .StartAnimation(property, &animation);
    }
    let animation = compositor.CreateSpringScalarAnimation()?;
    animation.SetDampingRatio(spring.damping)?;
    animation.SetPeriod(TimeSpan::from(spring.period))?;
    animation
        .InitialValueExpressions()?
        .Insert(h!("FinalValue"), &format!("{value}").into())?;
    target
        .cast::<CompositionObject>()?
        .StartAnimation(property, &animation)
}

/// Puts a property where it belongs at once. Stopping the animation and setting
/// the value is not enough: once a spring has moved an offset, even one that has
/// long settled, the value set can get lost and the visual stays where it was.
pub fn jump_scalar(
    compositor: &Compositor,
    target: &impl Interface,
    property: &HSTRING,
    value: f32,
) -> Result<()> {
    let animation = compositor.CreateScalarKeyFrameAnimation()?;
    animation.InsertKeyFrame(1.0, value)?;
    animation.SetDuration(TimeSpan::from(INSTANT))?;
    target
        .cast::<CompositionObject>()?
        .StartAnimation(property, &animation)
}

/// Starts quickly and eases out, so a change reads at once and lands softly.
pub fn fade(
    compositor: &Compositor,
    target: &impl Interface,
    opacity: f32,
    duration: Duration,
    delay: Duration,
) -> Result<()> {
    if reduced_motion() {
        let animation = compositor.CreateScalarKeyFrameAnimation()?;
        animation.InsertKeyFrame(1.0, opacity)?;
        animation.SetDuration(TimeSpan::from(INSTANT))?;
        return target
            .cast::<CompositionObject>()?
            .StartAnimation(h!("Opacity"), &animation);
    }
    let easing = compositor
        .CreateCubicBezierEasingFunction(Vector2 { X: 0.2, Y: 0.0 }, Vector2 { X: 0.0, Y: 1.0 })?;
    let animation = compositor.CreateScalarKeyFrameAnimation()?;
    animation.InsertKeyFrameWithEasingFunction(1.0, opacity, &easing)?;
    animation.SetDuration(TimeSpan::from(duration))?;
    animation.SetDelayTime(TimeSpan::from(delay))?;
    target
        .cast::<CompositionObject>()?
        .StartAnimation(h!("Opacity"), &animation)
}
