//! A software coast for a detented wheel, using the same curve as the dashboard.

use std::time::{Duration, Instant};

use openlogi_core::config::{MomentumParams, MomentumScrolling};
use openlogi_core::scroll::GlideCurve;

const BURST_GAP: Duration = Duration::from_millis(65);
const FRAME: Duration = Duration::from_millis(16);
const MAX_LATE_FRAME: Duration = Duration::from_millis(200);

#[derive(Default)]
pub(super) struct WheelGlide {
    burst: Option<Burst>,
    tail: Option<Tail>,
}

struct Burst {
    first: Instant,
    last: Instant,
    first_notches: f64,
    notches: f64,
    direction: i32,
    boost: f64,
}

struct Tail {
    start: Instant,
    next: Instant,
    curve: GlideCurve,
    emitted: i32,
    direction: i32,
    boost: f64,
}

impl WheelGlide {
    /// One physical vertical turn, in signed units of 1/120 of a notch.
    /// Physical turns always go through immediately. Three notches within
    /// short gaps arm the coast, starting only after the wheel falls quiet.
    pub(super) fn turn(&mut self, units: i32, gain: f64, params: MomentumParams, now: Instant) {
        if units == 0 {
            return;
        }
        let direction = if gain < 0.0 {
            -units.signum()
        } else {
            units.signum()
        };
        let notches = f64::from(units.unsigned_abs()) / 120.0;
        let previous = self.tail.take();
        if self.burst.as_ref().is_none_or(|burst| {
            direction != burst.direction
                || now < burst.last
                || now.saturating_duration_since(burst.last) >= BURST_GAP
        }) {
            let boost = previous
                .filter(|tail| {
                    tail.direction == direction
                        && now >= tail.start
                        && now < tail.start + tail.curve.duration()
                })
                .map_or(1.0, |tail| (tail.boost * params.repeat_boost()).min(3.0));
            self.burst = Some(Burst {
                first: now,
                last: now,
                first_notches: notches,
                notches,
                direction,
                boost,
            });
            return;
        }
        let Some(burst) = &mut self.burst else {
            return;
        };
        burst.last = now;
        burst.notches += notches;
        let elapsed = now.saturating_duration_since(burst.first).as_secs_f64();
        if burst.notches < 3.0 || elapsed <= 0.0 {
            return;
        }
        let speed = (burst.notches - burst.first_notches) / elapsed
            * params.pixels_per_notch()
            * gain.abs();
        let speed = speed.min(params.max_glide_speed()) * burst.boost;
        let units_per_pixel = 120.0 / f64::from(MomentumScrolling::default().pixels_per_notch);
        let start = now + BURST_GAP;
        self.tail = Some(Tail {
            start,
            next: start + FRAME,
            curve: GlideCurve::new(
                speed * units_per_pixel,
                params.glide_shape(),
                params.glide_length(),
            ),
            emitted: 0,
            direction,
            boost: burst.boost,
        });
    }

    pub(super) fn deadline(&self) -> Option<Instant> {
        self.tail.as_ref().map(|tail| tail.next)
    }

    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    /// Only the distance since the previous frame. Discard a late tail after sleep.
    pub(super) fn step(&mut self, now: Instant) -> i32 {
        let Some(tail) = &mut self.tail else {
            return 0;
        };
        if now < tail.next {
            return 0;
        }
        if now.saturating_duration_since(tail.next) > MAX_LATE_FRAME {
            self.clear();
            return 0;
        }
        self.burst = None;
        let elapsed = now.saturating_duration_since(tail.start);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "rounded units; validated speed, boost and length bound the full coast below i32::MAX"
        )]
        let position = tail.curve.position_at(elapsed).round() as i32;
        let delta = (position - tail.emitted) * tail.direction;
        tail.emitted = position;
        if elapsed >= tail.curve.duration() {
            self.tail = None;
        } else {
            tail.next = (now + FRAME).min(tail.start + tail.curve.duration());
        }
        delta
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params() -> MomentumParams {
        MomentumScrolling {
            enabled: true,
            ..MomentumScrolling::default()
        }
        .resolve()
        .unwrap()
    }

    fn flick(glide: &mut WheelGlide, at: Instant, gain: f64, sign: i32) {
        for elapsed in [0, 20, 40] {
            glide.turn(
                sign * 120,
                gain,
                params(),
                at + Duration::from_millis(elapsed),
            );
        }
    }

    #[test]
    fn slow_steps_and_a_stationary_wheel_generate_no_glide() {
        let t = Instant::now();
        let mut glide = WheelGlide::default();
        for ms in [0, 80, 160, 240, 320] {
            glide.turn(120, 1.0, params(), t + Duration::from_millis(ms));
            assert!(glide.deadline().is_none());
        }
        assert_eq!(glide.step(t + Duration::from_secs(10)), 0);
    }

    #[test]
    fn fast_detents_run_the_configured_curve_to_a_finite_stop_and_respect_direction() {
        let t = Instant::now();
        let mut glide = WheelGlide::default();
        flick(&mut glide, t, -1.0, 1);
        assert_eq!(glide.step(t + Duration::from_millis(50)), 0);
        let mut total = 0;
        while let Some(next) = glide.deadline() {
            let step = glide.step(next);
            assert!(step <= 0);
            total += step;
        }
        // Two measured notches in 40 ms, ×120 output units, ×0.4 s length.
        assert_eq!(total, -2400);
        assert_eq!(glide.step(t + Duration::from_secs(10)), 0);
    }

    #[test]
    fn a_new_turn_stops_the_tail_and_only_a_repeated_flick_launches_again() {
        let t = Instant::now();
        let mut glide = WheelGlide::default();
        flick(&mut glide, t, 1.0, 1);
        let next = glide.deadline().unwrap();
        let first = glide.step(next);
        let again = next + FRAME;
        glide.turn(120, 1.0, params(), again);
        assert!(glide.deadline().is_none());
        for elapsed in [20, 40] {
            glide.turn(120, 1.0, params(), again + Duration::from_millis(elapsed));
        }
        assert!(glide.step(glide.deadline().unwrap()) > first);
        glide.turn(-120, 1.0, params(), again + Duration::from_millis(170));
        assert!(glide.deadline().is_none());
        flick(&mut glide, again + Duration::from_secs(1), 1.0, 1);
        assert_eq!(glide.step(again + Duration::from_secs(3)), 0);
        assert!(glide.deadline().is_none());
    }
}
