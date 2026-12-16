//! Colours: the ones Windows offers, and the maths of the picker.

use kraken_core::config::Rgb;

/// The grid of Settings > Personalisation > Colours, in the same order.
pub const WINDOWS: [u32; 48] = [
    0xFFB900, 0xE74856, 0x0078D7, 0x0099BC, 0x7A7574, 0x767676, 0xFF8C00, 0xE81123, 0x0063B1,
    0x2D7D9A, 0x5D5A58, 0x4C4A48, 0xF7630C, 0xEA005E, 0x8E8CD8, 0x00B7C3, 0x68768A, 0x69797E,
    0xCA5010, 0xC30052, 0x6B69D6, 0x038387, 0x515C6B, 0x4A5459, 0xDA3B01, 0xE3008C, 0x8764B8,
    0x00B294, 0x567C73, 0x647C64, 0xEF6950, 0xBF0077, 0x744DA9, 0x018574, 0x486860, 0x525E54,
    0xD13438, 0xC239B3, 0xB146C2, 0x00CC6A, 0x498205, 0x847545, 0xFF4343, 0x9A0089, 0x881798,
    0x10893E, 0x107C10, 0x7E735F,
];

pub fn rgb(v: u32) -> Rgb {
    Rgb((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

/// Hue 0–360, saturation and value 0–1.
pub fn to_hsv(c: Rgb) -> (f32, f32, f32) {
    let (r, g, b) = (c.0 as f32 / 255.0, c.1 as f32 / 255.0, c.2 as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

pub fn from_hsv(h: f32, s: f32, v: f32) -> Rgb {
    let f = |n: f32| {
        let k = (n + h / 60.0).rem_euclid(6.0);
        let x = v - v * s * k.min(4.0 - k).clamp(0.0, 1.0);
        (x * 255.0).round() as u8
    };
    Rgb(f(5.0), f(3.0), f(1.0))
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let m = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Rgb(m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hsv_goes_and_comes_back() {
        for v in WINDOWS.into_iter().chain([0, 0xFFFFFF, 0x00FF00, 0x0000FF]) {
            let c = rgb(v);
            let (h, s, v) = to_hsv(c);
            assert_eq!(from_hsv(h, s, v), c);
        }
    }
}
