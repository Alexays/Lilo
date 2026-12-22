//! The color a page of the app's own lies on: the space's, as sidebarTheme.ts lights it for the sidebar, then moved toward
//! white or sunk below it.
#![expect(clippy::unreadable_literal, reason = "colors are read as six digits")]
use super::theme::{byte, channels, contrast, hex, mix, readable};
use lilo_terminal::Rgb;

type Row = [f64; 3];

/// Linear sRGB to the cones' answer, whose cube root `TO_LAB` reads, and back.
const TO_CONES: [Row; 3] = [
    [0.4122214708, 0.5363325363, 0.0514459929],
    [0.2119034982, 0.6806995451, 0.1073969566],
    [0.0883024619, 0.2817188376, 0.6299787005],
];
const TO_LAB: [Row; 3] = [
    [0.2104542553, 0.793617785, -0.0040720468],
    [1.9779984951, -2.428592205, 0.4505937099],
    [0.0259040371, 0.7827717662, -0.808675766],
];
const FROM_LAB: [Row; 3] = [
    [1., 0.3963377774, 0.2158037573],
    [1., -0.1055613458, -0.0638541728],
    [1., -0.0894841775, -1.291485548],
];
const FROM_CONES: [Row; 3] = [
    [4.0767416621, -3.3077115913, 0.2309699292],
    [-1.2684380046, 2.6097574011, -0.3413193965],
    [-0.0041960863, -0.7034186147, 1.707614701],
];

fn times(matrix: &[Row; 3], [x, y, z]: Row) -> Row {
    matrix.map(|[a, b, c]| a.mul_add(x, b.mul_add(y, c * z)))
}

fn linear(channel: f64) -> f64 {
    let c = channel / 255.;
    if c <= 0.03928 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// The color at `lightness` with the hue of `a` and `b` and as much of their chroma as sRGB holds there.
fn at(lightness: f64, a: f64, b: f64) -> Rgb {
    let linear = |scale: f64| {
        let cones = times(&FROM_LAB, [lightness, a * scale, b * scale]);
        times(&FROM_CONES, cones.map(|c| c * c * c))
    };
    let fits = |scale| linear(scale).iter().all(|c| (0. ..=1.).contains(c));
    let (mut low, mut high) = (0., 1.);
    if fits(1.) {
        low = 1.;
    } else {
        for _ in 0..16 {
            let middle = f64::midpoint(low, high);
            if fits(middle) {
                low = middle;
            } else {
                high = middle;
            }
        }
    }
    let [r, g, b] = linear(low).map(|c| {
        let c = c.clamp(0., 1.);
        let c = if c <= 0.0031308 {
            12.92 * c
        } else {
            1.055_f64.mul_add(c.powf(1. / 2.4), -0.055)
        };
        byte(c * 255.)
    });
    Rgb { r, g, b }
}

/// Whether the sidebar's three levels of text each read on `color`, one below the other.
fn reads(color: Rgb, dark: bool) -> bool {
    let [primary, secondary, muted] = if dark {
        [0xededf0, 0xb6b6be, 0x8c8c96]
    } else {
        [0x18181b, 0x3f3f46, 0x62626c]
    }
    .map(hex);
    let light = contrast(hex(0xf8f9fd), color) >= contrast(hex(0x1d1d1f), color);
    let raised = mix(color, primary, if dark { 0.16 } else { 0.08 });
    if light != dark || contrast(hex(0x6a56ee), color) < 15. || contrast(primary, raised) < 60. {
        return false;
    }
    let secondary = contrast(readable(secondary, 60., color), color);
    let muted = contrast(readable(muted, 45., color), color);
    secondary >= 60. && muted >= 45. && contrast(primary, color) > secondary && secondary > muted
}

/// `spaceSurfaceColor` of sidebarTheme.ts: as much lighter or darker as the text on it needs.
fn sidebar(color: Rgb, dark: bool) -> Rgb {
    if reads(color, dark) {
        return color;
    }
    let cones = times(&TO_CONES, channels(color).map(linear));
    let [lightness, a, b] = times(&TO_LAB, cones.map(f64::cbrt));
    let mut step = 1.;
    loop {
        let moved = if dark { -step } else { step } / 200.;
        let next = (lightness + moved).clamp(0., 1.);
        let found = at(next, a, b);
        if reads(found, dark) || !(0.001..0.999).contains(&next) {
            return found;
        }
        step += 1.;
    }
}

/// What lies beside the sidebar of a space of this color, or of none.
pub fn surface(space: Option<Rgb>, dark: bool) -> Rgb {
    let own = hex(if dark { 0x222222 } else { 0xeaeaea });
    let sidebar = sidebar(space.unwrap_or(own), dark);
    if dark {
        mix(sidebar, hex(0), 0.25)
    } else {
        mix(sidebar, hex(0xffffff), 0.84)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_lies_on_its_space_s_color() {
        assert_eq!(surface(None, true), hex(0x1a1a1a));
        assert_eq!(surface(None, false), hex(0xfcfcfc));
        for space in [0x5865f2, 0xf9e2af, 0x2e7d32, 0xff0000, 0xffffff, 0x000000] {
            for dark in [true, false] {
                let color = sidebar(hex(space), dark);
                assert!(reads(color, dark), "{space:06x} {color:?}");
            }
        }
        // The hue stays: a blue space's surface is bluer than it is red.
        for dark in [true, false] {
            let blue = surface(Some(hex(0x5865f2)), dark);
            assert!(blue.b > blue.r, "{blue:?}");
        }
    }
}
