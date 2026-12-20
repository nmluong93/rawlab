//! Interpolation of Fujifilm X-Trans sensors (a 6x6 color pattern) to three samples per pixel,
//! done once at decode so the rest of the pipeline treats the photo like a linear DNG
//! ([`SensorLayout::Rgb`](super::SensorLayout::Rgb)).
//!
//! Green first: a green site keeps its value, any other takes the mean of the green sites
//! around it. Red and blue then follow by color difference: the mean of (value - green) over
//! the nearby sites of that color, added to the pixel's green. That keeps edges sharper than
//! averaging the colors directly and cannot make colors up in flat areas. Neighbours come from
//! the 3x3 window, or the 5x5 one where the 3x3 has none of that color (and at the borders).
//!
//! Every process version uses this interpolation. A better one later must be chosen by process
//! version, like the Bayer demosaic, so photos already edited keep their look.

use rayon::prelude::*;

/// A 6x6 X-Trans pattern: `cfa[y][x]` is the color (0 red, 1 green, 2 blue) at (x, y).
pub(super) type XTransCfa = [[u8; 6]; 6];

/// Offsets of the sites of one color around a pattern position: the 3x3 window first, then
/// the 5x5 one.
type Neighbours = [Vec<(isize, isize)>; 2];

/// Interpolates a cropped X-Trans mosaic (`w * h` samples, `cfa` already in phase with its
/// origin) to RGB. The result is black-subtracted and scaled so `white` maps to 65535; values
/// below black clamp to 0.
pub(super) fn interpolate(
    mosaic: &[u16],
    w: usize,
    h: usize,
    cfa: &XTransCfa,
    black: f32,
    white: f32,
) -> Vec<u16> {
    let scale = 65535.0 / (white - black);
    // Normalized on read rather than copied: a 40 MP f32 copy would cost 160 MB more at peak.
    let lin = |i: usize| (mosaic[i] as f32 - black) * scale;
    let color = |x: usize, y: usize| cfa[y % 6][x % 6] as usize;
    let table = neighbour_table(cfa);
    let around = |x: usize, y: usize, ch: usize| &table[(y % 6) * 6 + x % 6][ch];

    // Mean of `f` over the sites of color `ch` near (x, y), or `None` if there are none.
    let mean = |x: usize, y: usize, ch: usize, f: &dyn Fn(usize) -> f32| -> Option<f32> {
        for ring in around(x, y, ch) {
            let (mut sum, mut n) = (0.0f32, 0u32);
            for &(dx, dy) in ring {
                let (sx, sy) = (x as isize + dx, y as isize + dy);
                if sx >= 0 && sy >= 0 && (sx as usize) < w && (sy as usize) < h {
                    sum += f(sy as usize * w + sx as usize);
                    n += 1;
                }
            }
            if n > 0 {
                return Some(sum / n as f32);
            }
        }
        None
    };

    let mut green = vec![0.0f32; w * h];
    green.par_chunks_mut(w).enumerate().for_each(|(y, row)| {
        for (x, g) in row.iter_mut().enumerate() {
            let i = y * w + x;
            *g = if color(x, y) == 1 {
                lin(i)
            } else {
                mean(x, y, 1, &|j| lin(j)).unwrap_or(lin(i))
            };
        }
    });

    let mut out = vec![0u16; w * h * 3];
    out.par_chunks_mut(w * 3).enumerate().for_each(|(y, row)| {
        for x in 0..w {
            let i = y * w + x;
            let own = color(x, y);
            for ch in 0..3 {
                let v = if ch == own {
                    lin(i)
                } else if ch == 1 {
                    green[i]
                } else {
                    green[i] + mean(x, y, ch, &|j| lin(j) - green[j]).unwrap_or(0.0)
                };
                row[x * 3 + ch] = v.round().clamp(0.0, 65535.0) as u16;
            }
        }
    });
    out
}

/// For each of the 36 pattern positions and each color, where the sites of that color are.
fn neighbour_table(cfa: &XTransCfa) -> Vec<[Neighbours; 3]> {
    let mut table = Vec::with_capacity(36);
    for py in 0..6isize {
        for px in 0..6isize {
            let ring = |ch: usize, r: isize| {
                let mut v = Vec::new();
                for dy in -r..=r {
                    for dx in -r..=r {
                        let c = cfa[(py + dy).rem_euclid(6) as usize][(px + dx).rem_euclid(6) as usize];
                        if (dx, dy) != (0, 0) && c as usize == ch {
                            v.push((dx, dy));
                        }
                    }
                }
                v
            };
            table.push([0, 1, 2].map(|ch| [ring(ch, 1), ring(ch, 2)]));
        }
    }
    table
}

/// Fujifilm's X-Trans pattern (as in the X-T3, from its sensor origin), for tests.
#[cfg(test)]
pub(super) const FUJI_PATTERN: &str = "GGRGGBGGBGGRBRGRBGGGBGGRGGRGGBRBGBRG";

/// Parses a 36-letter R/G/B pattern, row by row.
#[cfg(test)]
pub(super) fn parse_pattern(p: &str) -> XTransCfa {
    let mut cfa = [[0u8; 6]; 6];
    for (i, c) in p.bytes().enumerate() {
        cfa[i / 6][i % 6] = match c {
            b'R' => 0,
            b'G' => 1,
            _ => 2,
        };
    }
    cfa
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mosaic of `w * h` sites whose camera RGB at (x, y) is `f(x, y)` in 0..1.
    fn mosaic(
        w: usize,
        h: usize,
        cfa: &XTransCfa,
        black: f32,
        white: f32,
        f: impl Fn(usize, usize) -> [f32; 3],
    ) -> Vec<u16> {
        (0..w * h)
            .map(|i| {
                let (x, y) = (i % w, i / w);
                let v = f(x, y)[cfa[y % 6][x % 6] as usize];
                (black + v * (white - black)).round() as u16
            })
            .collect()
    }

    #[test]
    fn every_position_finds_each_color_nearby() {
        let table = neighbour_table(&parse_pattern(FUJI_PATTERN));
        for (pos, colors) in table.iter().enumerate() {
            for (ch, rings) in colors.iter().enumerate() {
                assert!(!rings[1].is_empty(), "no {ch} within 5x5 at {pos}");
            }
            // X-Trans puts green next to every site.
            assert!(!colors[1][0].is_empty(), "no green in 3x3 at {pos}");
        }
    }

    #[test]
    fn a_flat_color_comes_back_exactly_everywhere() {
        let cfa = parse_pattern(FUJI_PATTERN);
        let (w, h, black, white) = (17, 13, 1024.0, 16383.0);
        let rgb = [0.6, 0.3, 0.15];
        let data = mosaic(w, h, &cfa, black, white, |_, _| rgb);
        let out = interpolate(&data, w, h, &cfa, black, white);
        assert_eq!(out.len(), w * h * 3);
        for px in out.as_chunks::<3>().0 {
            for ch in 0..3 {
                let want = rgb[ch] * 65535.0;
                assert!((px[ch] as f32 - want).abs() <= 6.0, "{px:?} vs {rgb:?}");
            }
        }
    }

    #[test]
    fn a_smooth_gradient_stays_close() {
        let cfa = parse_pattern(FUJI_PATTERN);
        let (w, h) = (48, 36);
        let f = |x: usize, y: usize| {
            let (u, v) = (x as f32 / w as f32, y as f32 / h as f32);
            [0.2 + 0.6 * u, 0.3 + 0.4 * v, 0.7 - 0.5 * u * v]
        };
        let data = mosaic(w, h, &cfa, 0.0, 65535.0, f);
        let out = interpolate(&data, w, h, &cfa, 0.0, 65535.0);
        let mut worst = 0.0f32;
        for y in 2..h - 2 {
            for x in 2..w - 2 {
                let want = f(x, y);
                for ch in 0..3 {
                    let got = out[(y * w + x) * 3 + ch] as f32 / 65535.0;
                    worst = worst.max((got - want[ch]).abs());
                }
            }
        }
        assert!(worst < 0.02, "worst error {worst}");
    }

    #[test]
    fn values_below_black_clamp_to_zero_and_white_maps_to_full_scale() {
        let cfa = parse_pattern(FUJI_PATTERN);
        let data = vec![1000u16; 36];
        assert!(
            interpolate(&data, 6, 6, &cfa, 1024.0, 4095.0)
                .iter()
                .all(|&v| v == 0)
        );
        let data = vec![4095u16; 36];
        assert!(
            interpolate(&data, 6, 6, &cfa, 1024.0, 4095.0)
                .iter()
                .all(|&v| v == 65535)
        );
    }
}
