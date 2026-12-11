// Copyright 2026 Joseph Anthony Abbott III
//
// Licensed under the Apache License, Version 2.0 (the "License");
// you may not use this file except in compliance with the License.
// You may obtain a copy of the License at
//
//     http://www.apache.org/licenses/LICENSE-2.0
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific language governing permissions and
// limitations under the License.

//! Sine and cosine of nadir-core's own, built from `+`, `-`, `*`, `/` and
//! `floor` alone, so that they give the same bits on every system
//! (ADR-0106). The standard library's `sin` and `cos` call the platform's
//! math library, whose results may differ in the last bit from one system
//! to another, which would make a replay hash differently on each.

use std::f64::consts::FRAC_2_PI;

/// The first 31 significant bits of π/2: the 22 bits below them are zero,
/// so `k × PIO2_HI` is exact for every whole `k` below 2^22 in size.
const PIO2_HI: f64 = f64::from_bits(0x3FF9_21FB_5440_0000);

/// π/2 less [`PIO2_HI`], to within 4 × 10⁻²⁷.
const PIO2_LO: f64 = f64::from_bits(0x3DD0_B461_1A62_6331);

/// The sine and cosine of `angle`, in radians, as [`f32::sin_cos`] gives
/// them, but the same bits on every system: they are worked out in `f64`
/// with `+`, `-`, `*`, `/` and `floor` alone, which round alike everywhere,
/// and then rounded to `f32` (ADR-0106).
///
/// They are within one unit in the last place of the exact values for
/// every angle up to 2^22 × π/2 (about 6.6 million radians) in size, and
/// most are exactly the nearest `f32`. A larger angle still gives the same
/// bits everywhere, but less exactly. A NaN or an infinity gives NaNs, and
/// a zero gives itself and 1.
///
/// # Examples
///
/// ```
/// use nadir_core::math::sin_cos;
///
/// assert_eq!(sin_cos(0.0), (0.0, 1.0));
/// let (sin, cos) = sin_cos(std::f32::consts::FRAC_PI_2);
/// assert_eq!(sin, 1.0);
/// assert!(cos.abs() < 1e-7);
/// ```
pub fn sin_cos(angle: f32) -> (f32, f32) {
    if angle == 0.0 {
        // A zero keeps its sign, as the standard library's does.
        return (angle, 1.0);
    }
    // The angle less the nearest multiple of π/2, k × π/2: within π/4
    // either way. For k below 2^22 in size, k × PIO2_HI is exact, and the
    // subtraction from the angle close to it is too.
    let (mut rest, mut quarter) = less_quarter_turns(f64::from(angle));
    // Past that, k × PIO2_HI is rounded, and what is left can be far more
    // than π/4: two more steps bring even the largest `f32` within it.
    let mut steps = 0;
    while rest.abs() > 1.0 && steps < 2 {
        let (less, more) = less_quarter_turns(rest);
        rest = less;
        quarter += more;
        steps += 1;
    }
    let (sin, cos) = (sin_within_an_eighth(rest), cos_within_an_eighth(rest));
    let quarter = quarter - 4.0 * (quarter * 0.25).floor();
    let (sin, cos) = if quarter == 0.0 {
        (sin, cos)
    } else if quarter == 1.0 {
        (cos, -sin)
    } else if quarter == 2.0 {
        (-sin, -cos)
    } else {
        // 3, or NaN, whose sine and cosine are NaN either way.
        (-cos, sin)
    };
    // `as` rounds to the nearest `f32`, as IEEE 754 does everywhere.
    (sin as f32, cos as f32)
}

/// `x` less the nearest multiple of π/2, k × π/2, and which quarter turn k
/// is, k mod 4, exact while k is below 2^53 in size.
fn less_quarter_turns(x: f64) -> (f64, f64) {
    let k = (x * FRAC_2_PI + 0.5).floor();
    let rest = (x - k * PIO2_HI) - k * PIO2_LO;
    (rest, k - 4.0 * (k * 0.25).floor())
}

/// The sine of `x`, for `x` within π/4 either way: its Taylor series up to
/// the 13th power, whose error there is below 2.1 × 10⁻¹⁴.
fn sin_within_an_eighth(x: f64) -> f64 {
    let x2 = x * x;
    let series = -1.0 / 6.0
        + x2 * (1.0 / 120.0
            + x2 * (-1.0 / 5_040.0
                + x2 * (1.0 / 362_880.0
                    + x2 * (-1.0 / 39_916_800.0 + x2 * (1.0 / 6_227_020_800.0)))));
    x + x * x2 * series
}

/// The cosine of `x`, for `x` within π/4 either way: its Taylor series up
/// to the 14th power, whose error there is below 1.1 × 10⁻¹⁵.
fn cos_within_an_eighth(x: f64) -> f64 {
    let x2 = x * x;
    let series = -0.5
        + x2 * (1.0 / 24.0
            + x2 * (-1.0 / 720.0
                + x2 * (1.0 / 40_320.0
                    + x2 * (-1.0 / 3_628_800.0
                        + x2 * (1.0 / 479_001_600.0 + x2 * (-1.0 / 87_178_291_200.0))))));
    1.0 + x2 * series
}

#[cfg(test)]
mod tests {
    use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, PI, TAU};

    use super::*;

    /// How many `f32`s lie between `a` and `b`: 0 when they are the same
    /// number, a zero of either sign alike.
    fn ulps_apart(a: f32, b: f32) -> u32 {
        fn ordered(x: f32) -> i64 {
            let bits = i64::from(x.to_bits());
            if bits & 0x8000_0000 != 0 {
                0x8000_0000 - bits
            } else {
                bits
            }
        }
        u32::try_from((ordered(a) - ordered(b)).unsigned_abs()).expect("a few apart")
    }

    /// The sine and cosine of `angle`, nearly exact: the platform's `f64`
    /// functions, whose error is far below an `f32`'s last place, rounded.
    fn reference(angle: f32) -> (f32, f32) {
        let x = f64::from(angle);
        (x.sin() as f32, x.cos() as f32)
    }

    #[track_caller]
    fn assert_close(angle: f32) {
        let (sin, cos) = sin_cos(angle);
        let (want_sin, want_cos) = reference(angle);
        assert!(
            ulps_apart(sin, want_sin) <= 1 && ulps_apart(cos, want_cos) <= 1,
            "{angle}: ({sin}, {cos}), not ({want_sin}, {want_cos})"
        );
    }

    #[test]
    fn the_pieces_of_a_quarter_turn_add_up_to_it() {
        // The low 22 bits of the high part's mantissa are zero.
        assert_eq!(PIO2_HI.to_bits() & ((1 << 22) - 1), 0);
        assert_eq!(PIO2_HI + PIO2_LO, std::f64::consts::FRAC_PI_2);
    }

    #[test]
    fn a_zero_gives_itself_and_one() {
        assert_eq!(sin_cos(0.0), (0.0, 1.0));
        let (sin, cos) = sin_cos(-0.0);
        assert_eq!((sin.to_bits(), cos), ((-0.0f32).to_bits(), 1.0));
    }

    #[test]
    fn nan_and_the_infinities_give_nans() {
        for angle in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let (sin, cos) = sin_cos(angle);
            assert!(sin.is_nan() && cos.is_nan(), "{angle}: ({sin}, {cos})");
        }
    }

    #[test]
    fn each_quarter_turn_has_its_signs() {
        // A little past each multiple of π/4, in every quarter, both ways.
        let cases = [
            (0.3, (1.0, 1.0)),
            (FRAC_PI_2 + 0.3, (1.0, -1.0)),
            (PI + 0.3, (-1.0, -1.0)),
            (PI + FRAC_PI_2 + 0.3, (-1.0, 1.0)),
            (-0.3, (-1.0, 1.0)),
            (-FRAC_PI_2 - 0.3, (-1.0, -1.0)),
        ];
        for (angle, (sin_sign, cos_sign)) in cases {
            let (sin, cos) = sin_cos(angle);
            assert_eq!(
                (sin.signum(), cos.signum()),
                (sin_sign, cos_sign),
                "{angle}"
            );
            assert_close(angle);
        }
        let (sin, cos) = sin_cos(FRAC_PI_2);
        assert_eq!(sin, 1.0);
        assert_eq!(cos, reference(FRAC_PI_2).1);
        let (sin, cos) = sin_cos(PI);
        assert_eq!(cos, -1.0);
        assert_eq!(sin, reference(PI).0);
    }

    #[test]
    fn it_is_within_one_last_place_of_the_exact_values() {
        // Every 1/1000 of a radian over ten turns either way, then
        // every 1/16 out to a hundred thousand radians, and the multiples of
        // π/4 and their neighbors, where the reduction is hardest.
        for step in -62_832..=62_832 {
            assert_close(step as f32 / 1_000.0);
        }
        for step in -1_600_000..=1_600_000 {
            assert_close(step as f32 / 16.0);
        }
        for eighth in -2_000..=2_000 {
            let angle = eighth as f32 * FRAC_PI_4;
            assert_close(angle);
            assert_close(angle.next_up());
            assert_close(angle.next_down());
        }
        // Near the bound of exactness.
        assert_close(6_000_000.5);
        assert_close(-6_500_000.0);
    }

    #[test]
    fn an_angle_past_the_bound_still_gives_a_sine_and_a_cosine() {
        // Every power of two from 2^23 to the largest `f32`, its
        // neighbors, and a point between: less exact, but on the unit
        // circle.
        let mut power = 8_388_608.0f32;
        while power.is_finite() {
            for angle in [power, power.next_up(), -power.next_down(), power * 1.3] {
                let (sin, cos) = sin_cos(angle);
                assert!(
                    (sin * sin + cos * cos - 1.0).abs() < 2e-7,
                    "{angle}: ({sin}, {cos})"
                );
            }
            power *= 2.0;
        }
        let (sin, cos) = sin_cos(f32::MAX);
        assert!((sin * sin + cos * cos - 1.0).abs() < 2e-7, "({sin}, {cos})");
    }

    #[test]
    fn sine_and_cosine_make_a_unit_vector() {
        for step in 0..=10_000 {
            let angle = step as f32 * TAU / 10_000.0;
            let (sin, cos) = sin_cos(angle);
            assert!((sin * sin + cos * cos - 1.0).abs() < 2e-7, "{angle}");
        }
    }

    #[test]
    fn it_gives_these_bits_on_every_system() {
        // Bits that CI checks on Linux, Windows and macOS: a change of any
        // of them means the function no longer gives the same bits
        // everywhere, or was changed, and every stored hash of turned
        // entities with it (ADR-0106).
        let pinned = [
            (0.1f32, 0x3dcc_7577u32, 0x3f7e_b898u32),
            (1.0, 0x3f57_6aa4, 0x3f0a_5140),
            (-1.0, 0xbf57_6aa4, 0x3f0a_5140),
            (FRAC_PI_4, 0x3f35_04f3, 0x3f35_04f3),
            (FRAC_PI_2, 0x3f80_0000, 0xb33b_bd2e),
            (2.5, 0x3f19_3578, 0xbf4d_17bf),
            (PI, 0xb3bb_bd2e, 0xbf80_0000),
            (-PI, 0x33bb_bd2e, 0xbf80_0000),
            (4.0, 0xbf41_bdcf, 0xbf27_5530),
            (-5.5, 0x3f34_9e4a, 0x3f35_6b62),
            (TAU, 0x343b_bd2e, 0x3f80_0000),
            (10.0, 0xbf0b_44f8, 0xbf56_cd64),
            (100.0, 0xbf01_a12e, 0x3f5c_c0ee),
            (1_234.5, 0x3e14_e299, 0xbf7d_4796),
            (-98_765.43, 0xbd23_285a, 0x3f7f_cbfd),
            (6_000_000.5, 0xbf7f_49c8, 0xbd98_9db2),
        ];
        for (angle, sin, cos) in pinned {
            let found = sin_cos(angle);
            assert_eq!(
                (found.0.to_bits(), found.1.to_bits()),
                (sin, cos),
                "{angle}: ({}, {})",
                found.0,
                found.1
            );
        }
    }
}
