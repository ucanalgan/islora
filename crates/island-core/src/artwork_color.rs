//! Extracts an accessible accent from album artwork.

#[derive(Clone, Copy, Default)]
struct HueBucket {
    count: usize,
    chroma: u64,
    weighted_rgb: [u64; 3],
}

/// Chooses a sufficiently common, chromatic hue and ensures it is legible on black.
pub fn extract_accent(pixels: &[[u8; 4]]) -> Option<[u8; 3]> {
    let mut buckets = [HueBucket::default(); 12];
    let mut opaque_count = 0usize;
    for &[r, g, b, alpha] in pixels {
        if alpha < 192 {
            continue;
        }
        opaque_count += 1;

        let max = r.max(g).max(b);
        let min = r.min(g).min(b);
        let chroma = max - min;
        if max < 32 || min >= 224 || chroma < 32 {
            continue;
        }

        let bucket = &mut buckets[hue_bucket([r, g, b], max, chroma)];
        let weight = u64::from(chroma);
        bucket.count += 1;
        bucket.chroma += weight;
        for (sum, channel) in bucket.weighted_rgb.iter_mut().zip([r, g, b]) {
            *sum += u64::from(channel) * weight;
        }
    }

    // max_by_key returns the last tied element, so reverse to prefer lower hues.
    let winner = buckets.iter().rev().max_by_key(|bucket| bucket.chroma)?;
    if winner.count < opaque_count.div_ceil(25).max(4) {
        return None;
    }

    let rgb = winner
        .weighted_rgb
        .map(|sum| ((sum + winner.chroma / 2) / winner.chroma) as u8);
    accessible_accent(rgb)
}

fn hue_bucket(rgb: [u8; 3], max: u8, chroma: u8) -> usize {
    let [r, g, b] = rgb.map(i32::from);
    let chroma = i32::from(chroma);
    // Keep hue in degrees times chroma to handle bucket boundaries exactly.
    let hue = if i32::from(max) == r {
        60 * (g - b)
    } else if i32::from(max) == g {
        120 * chroma + 60 * (b - r)
    } else {
        240 * chroma + 60 * (r - g)
    };
    (hue + 15 * chroma).div_euclid(30 * chroma).rem_euclid(12) as usize
}

fn contrast_on_black(rgb: [u8; 3]) -> f64 {
    let [r, g, b] = rgb.map(|channel| {
        let srgb = f64::from(channel) / 255.0;
        if srgb <= 0.04045 {
            srgb / 12.92
        } else {
            ((srgb + 0.055) / 1.055).powf(2.4)
        }
    });
    let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    (luminance + 0.05) / 0.05
}

fn meets_contrast(rgb: [u8; 3]) -> bool {
    let wave = rgb.map(|channel| (u16::from(channel) * 220 / 255) as u8);
    contrast_on_black(rgb) >= 3.0 && contrast_on_black(wave) >= 3.0
}

fn accessible_accent(rgb: [u8; 3]) -> Option<[u8; 3]> {
    if meets_contrast(rgb) {
        return Some(rgb);
    }

    // At this resolution every distinct quantized blend towards white is
    // representable. Contrast increases monotonically with the blend amount.
    const BLEND_SCALE: u32 = 65_536;
    let blend = |amount: u32| {
        rgb.map(|channel| {
            let channel = u32::from(channel);
            (channel + (255 - channel) * amount / BLEND_SCALE) as u8
        })
    };
    let mut low = 0;
    let mut high = BLEND_SCALE;
    while low < high {
        let mid = low + (high - low) / 2;
        if meets_contrast(blend(mid)) {
            high = mid;
        } else {
            low = mid + 1;
        }
    }
    let rgb = blend(low);
    meets_contrast(rgb).then_some(rgb)
}

#[cfg(test)]
mod tests {
    use super::extract_accent;

    #[test]
    fn extract_accent_rejects_neutral_dark_white_transparent_and_empty() {
        assert_eq!(extract_accent(&[]), None);
        for pixel in [
            [128, 128, 128, 255],
            [20, 0, 0, 255],
            [250, 250, 250, 255],
            [255, 0, 0, 191],
            [160, 140, 140, 255],
        ] {
            assert_eq!(extract_accent(&[pixel; 100]), None);
        }

        let mut sparse = [[128, 128, 128, 255]; 100];
        sparse[..3].fill([255, 0, 0, 255]);
        assert_eq!(extract_accent(&sparse), None);
        sparse[3] = [255, 0, 0, 255];
        assert!(extract_accent(&sparse).is_some());

        let mut over_threshold = sparse.to_vec();
        over_threshold.push([128, 128, 128, 255]);
        assert_eq!(extract_accent(&over_threshold), None);
        over_threshold[4] = [255, 0, 0, 255];
        assert!(extract_accent(&over_threshold).is_some());

        let mut transparent_background = [[128, 128, 128, 191]; 200];
        transparent_background[..4].fill([0, 255, 0, 192]);
        assert_eq!(extract_accent(&transparent_background), Some([0, 255, 0]));
    }

    #[test]
    fn extract_accent_selects_dominant_hue_deterministically() {
        let mut pixels = [[255, 0, 0, 255]; 100];
        pixels[70..].fill([0, 0, 255, 255]);
        let red = extract_accent(&[[255, 0, 0, 255]; 4]).unwrap();
        assert_eq!(extract_accent(&pixels), Some(red));

        assert_eq!(extract_accent(&[[0, 255, 0, 255]; 4]), Some([0, 255, 0]));
        let blue = extract_accent(&[[0, 0, 255, 255]; 4]).unwrap();
        assert!(blue[2] > blue[0] && blue[2] > blue[1]);
        let dark_red = extract_accent(&[[48, 0, 0, 255]; 4]).unwrap();
        assert!(dark_red[0] > dark_red[1] && dark_red[0] > dark_red[2]);

        let mut tied = [[255, 0, 0, 255]; 8];
        tied[4..].fill([0, 255, 0, 255]);
        assert_eq!(extract_accent(&tied), Some(red));
        tied.reverse();
        assert_eq!(extract_accent(&tied), Some(red));

        let mut wrapped_red = [[240, 15, 0, 255]; 4];
        wrapped_red[2..].fill([240, 0, 15, 255]);
        let wrapped = extract_accent(&wrapped_red).unwrap();
        assert!(wrapped[0] > wrapped[1] && wrapped[1] == wrapped[2]);

        let mut weighted = [[0, 240, 0, 255]; 4];
        weighted[2..].fill([60, 180, 60, 255]);
        assert_eq!(extract_accent(&weighted), Some([20, 220, 20]));
        weighted.reverse();
        assert_eq!(extract_accent(&weighted), Some([20, 220, 20]));

        let mut chroma_winner = [[0, 255, 0, 255]; 9];
        chroma_winner[4..].fill([100, 50, 50, 255]);
        assert_eq!(extract_accent(&chroma_winner), Some([0, 255, 0]));
    }

    #[test]
    fn extract_accent_meets_black_contrast_for_fill_and_wave() {
        for pixel in [[48, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255]] {
            let rgb = extract_accent(&[pixel; 4]).unwrap();
            for alpha in [255, 220] {
                let linear = rgb.map(|channel| {
                    let srgb = f64::from(u16::from(channel) * alpha / 255) / 255.0;
                    if srgb <= 0.04045 {
                        srgb / 12.92
                    } else {
                        ((srgb + 0.055) / 1.055).powf(2.4)
                    }
                });
                let luminance = 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
                assert!((luminance + 0.05) / 0.05 >= 3.0, "{rgb:?} at {alpha}");
            }
        }
    }
}
