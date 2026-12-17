use crate::vision::Image;

type Sample = (&'static str, [usize; 4], u128);
const SAMPLES: &[Sample] = include!("portraits.in");

// Integral luminance in just the right-hand party strip. Coordinates use 3840×2160.
pub(in crate::plugins::wuthering) fn recognize(image: &Image) -> [Option<&'static str>; 3] {
    let (w, h) = (image.width, image.height);
    if w < 960 || h < 540 || (w * 9).abs_diff(h * 16) > h / 8 || image.bgra.len() != 4 * w * h {
        return [None; 3];
    }
    let scale = |n| (n * h + 1080) / 2160;
    let left = scale(3500);
    let stride = scale(3660) - left + 1;
    let mut sums = vec![0u64; stride * (scale(200) + 3)];
    std::array::from_fn(|slot| {
        let top = scale(400 + 268 * slot);
        for j in 1..=scale(200) + 1 {
            let mut row = 0;
            let start = ((top + j - 1) * w + left) * 4;
            for (i, pixel) in image.bgra[start..start + (stride - 1) * 4]
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
            {
                row += u64::from(pixel[0]) + 6 * u64::from(pixel[1]) + 3 * u64::from(pixel[2]);
                sums[j * stride + i + 1] = sums[(j - 1) * stride + i + 1] + row;
            }
        }
        let mut best = (None, 129);
        let mut second = 129;
        for &(name, [x, y, a, b], signature) in SAMPLES {
            let x = scale(x) - left;
            let y = scale(y + slot * 268) - top;
            let mut score = 129;
            let step = scale(4).max(1);
            for dy in [y, y - step, y + step, y - 2 * step, y + 2 * step] {
                for dx in [x, x - step, x + step] {
                    let bits = fingerprint(&sums, stride, dx, dy, scale(a), scale(b));
                    score = score.min((bits ^ signature).count_ones());
                }
            }
            if score < best.1 {
                if best.0 != Some(name) {
                    second = best.1
                }
                best = (Some(name), score)
            } else if best.0 != Some(name) {
                second = second.min(score)
            }
        }
        best.0.filter(|_| best.1 <= 24 && best.1 + 9 <= second)
    })
}

// Only positive evidence from the three no_target templates permits a middle click.
pub(in crate::plugins::wuthering) fn unlocked(image: &Image) -> bool {
    let (w, h) = (image.width, image.height);
    if w < 960 || h < 540 || (w * 9).abs_diff(h * 16) > h / 8 || image.bgra.len() != 4 * w * h {
        return false;
    }
    let scale = |n: usize| (n * h + 1080) / 2160;
    for ([x, y, width, height], reference) in [
        ([2875, 1918, 50, 55], 0xcfaa3baad10eeeef4451cecc46401513u128),
        ([2868, 1917, 61, 58], 0xffaaffa8713aefaa4444466056404500),
        ([2868, 1918, 62, 58], 0xffa8fea87138efbac4cc6e6256021507),
    ] {
        let (width, height) = (scale(width), scale(height));
        let stride = width + 1;
        let mut sums = vec![0; (height + 1) * stride];
        for j in 0..height {
            let mut sum = 0;
            let at = ((scale(y) + j) * w + scale(x)) * 4;
            for (i, [b, g, r, _]) in image.bgra[at..at + width * 4]
                .as_chunks::<4>()
                .0
                .iter()
                .enumerate()
            {
                sum += u64::from(*b) + 6 * u64::from(*g) + 3 * u64::from(*r);
                sums[(j + 1) * stride + i + 1] = sums[j * stride + i + 1] + sum;
            }
        }
        if (fingerprint(&sums, stride, 0, 0, width, height) ^ reference).count_ones() <= 18 {
            return true;
        }
    }
    false
}

fn fingerprint(sums: &[u64], stride: usize, x: usize, y: usize, w: usize, h: usize) -> u128 {
    let mut cells = [0u64; 81];
    for j in 0..9 {
        let y0 = y + j * h / 9;
        let y1 = y + (j + 1) * h / 9;
        for i in 0..9 {
            let x0 = x + i * w / 9;
            let x1 = x + (i + 1) * w / 9;
            let sum = sums[y1 * stride + x1] + sums[y0 * stride + x0]
                - sums[y0 * stride + x1]
                - sums[y1 * stride + x0];
            cells[j * 9 + i] = sum / ((x1 - x0) * (y1 - y0)) as u64;
        }
    }
    let mut bits = 0;
    for i in 0..64 {
        let k = i + i / 8;
        bits |= u128::from(cells[k] > cells[k + 1]) << (2 * i);
        bits |= u128::from(cells[k] > cells[k + 9]) << (2 * i + 1);
    }
    bits
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn covers_roster_and_rejects_empty_or_cropped_frames() {
        let names: std::collections::HashSet<_> = SAMPLES.iter().map(|s| s.0).collect();
        assert_eq!(names.len(), 58);
        for name in names {
            assert!(super::super::profiles::Profile::find(name).is_some())
        }
        for (width, height) in [(960, 540), (1920, 1080), (1024, 768)] {
            let frame = Image {
                width,
                height,
                bgra: vec![128; 4 * width * height],
            };
            assert_eq!(recognize(&frame), [None; 3]);
            assert!(!unlocked(&frame));
        }
    }

    #[test]
    #[ignore = "requires external lock icon fixtures"]
    fn replay_local_target_icons() {
        let bytes = std::fs::read(std::env::var_os("ONEMANAGER_TARGET_SAMPLES").unwrap()).unwrap();
        let mut data = bytes.as_slice();
        for _ in 0..3 {
            let [width, height, x, y, w, h] = std::array::from_fn(|_| {
                let n = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
                data = &data[4..];
                n
            });
            let mut frame = Image {
                width,
                height,
                bgra: vec![0; 4 * width * height],
            };
            for j in 0..h {
                let at = ((y + j) * width + x) * 4;
                frame.bgra[at..at + 4 * w].copy_from_slice(&data[j * 4 * w..(j + 1) * 4 * w]);
            }
            assert!(unlocked(&frame), "{width}");
            data = &data[4 * w * h..];
        }
        assert!(data.is_empty());
    }

    #[test]
    #[ignore = "requires external portrait fixtures"]
    fn replay_local_portrait_samples() {
        let path = std::env::var_os("ONEMANAGER_PORTRAIT_SAMPLES").unwrap();
        let bytes = std::fs::read(path).unwrap();
        let mut data = &bytes[..];
        let mut hits = 0;
        let mut scaled_hits = [0; 2];
        for &(name, [x, y, ref_width, _], _) in SAMPLES {
            let w = u32::from_le_bytes(data[..4].try_into().unwrap()) as usize;
            let h = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
            data = &data[8..];
            let width = 3840 * w / ref_width;
            let height = 2160 * w / ref_width;
            let scale = |p: usize| (p * width + 1920) / 3840;
            let mut frame = Image {
                width,
                height,
                bgra: vec![0; 4 * width * height],
            };
            for slot in 0..3 {
                for j in 0..h {
                    let at = ((scale(y + slot * 268) + j) * width + scale(x)) * 4;
                    frame.bgra[at..at + 4 * w].copy_from_slice(&data[j * 4 * w..(j + 1) * 4 * w]);
                }
            }
            assert_eq!(recognize(&frame), [Some(name); 3], "{name}");
            for (index, width) in [1280, 1920].into_iter().enumerate() {
                let height = width * 9 / 16;
                let scale = |n: usize| (n * width + 1920) / 3840;
                let mut smaller = Image {
                    width,
                    height,
                    bgra: vec![64; 4 * width * height],
                };
                let sw = scale(ref_width);
                let sh = scale(h * ref_width / w);
                for j in 0..sh {
                    for i in 0..sw {
                        let from =
                            4 * ((2 * j + 1) * h / (2 * sh) * w + (2 * i + 1) * w / (2 * sw));
                        let to = 4 * ((scale(y) + j) * width + scale(x) + i);
                        smaller.bgra[to..to + 4].copy_from_slice(&data[from..from + 4]);
                    }
                }
                let [got, b, c] = recognize(&smaller);
                assert_eq!((b, c), (None, None));
                if let Some(found) = got {
                    assert_eq!(found, name);
                    scaled_hits[index] += 1;
                }
            }
            hits += 1;
            data = &data[4 * w * h..];
        }
        eprintln!("Scaled 720p/1080p: {scaled_hits:?} of {hits}");
        assert!(scaled_hits[0] >= 64 && scaled_hits[1] == 68);
        assert_eq!(hits, 68);
        assert!(data.is_empty());
    }
}
