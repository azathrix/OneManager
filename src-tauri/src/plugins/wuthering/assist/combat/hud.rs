use super::Line;
use crate::vision::Image;
use std::{f32::consts::TAU, ops::Deref};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::plugins::wuthering) enum Element {
    Spectro,
    Fusion,
    Glacio,
}

#[derive(Clone)]
pub(in crate::plugins::wuthering) struct Frame {
    pub lines: Vec<Line>,
    pub concerto: Option<Element>,
}

impl From<Vec<Line>> for Frame {
    fn from(lines: Vec<Line>) -> Self {
        Self {
            lines,
            concerto: None,
        }
    }
}

impl Deref for Frame {
    type Target = [Line];

    fn deref(&self) -> &Self::Target {
        &self.lines
    }
}

fn arc_color(red: u8, green: u8, blue: u8) -> Option<Element> {
    let (r, g, b) = (f32::from(red), f32::from(green), f32::from(blue));
    let max = r.max(g).max(b);
    let spread = max - r.min(g).min(b);
    if max < 170.0 || spread * 255.0 < 100.0 * max {
        return None;
    }
    let hue = if max == r {
        (g - b) / spread
    } else if max == g {
        2.0 + (b - r) / spread
    } else {
        4.0 + (r - g) / spread
    } * 60.0;
    match hue.rem_euclid(360.0) {
        value if (34.0..=70.0).contains(&value) => Some(Element::Spectro),
        value if !(27.0..=354.0).contains(&value) => Some(Element::Fusion),
        value if (178.0..=229.0).contains(&value) => Some(Element::Glacio),
        _ => None,
    }
}

pub(in crate::plugins::wuthering) fn full_concerto(image: &Image) -> Option<Element> {
    const SECTORS: usize = 72;
    // The concerto ring is anchored to the bottom center. Coordinates and color
    // ranges are based on OK-WW's 4K box in BaseCombatTask at the documented revision.
    let scale = image.height as f32 / 2160.0;
    let cx = image.width as f32 / 2.0 - 426.0 * scale;
    let cy = 2005.0 * scale;
    let mut sectors = [None; SECTORS];
    for (index, sector) in sectors.iter_mut().enumerate() {
        let angle = TAU * index as f32 / SECTORS as f32;
        let (dy, dx) = angle.sin_cos();
        let sample = |radius: f32| {
            let x = (cx + radius * scale * dx).round() as usize;
            let y = (cy + radius * scale * dy).round() as usize;
            if x >= image.width || y >= image.height {
                return None;
            }
            let offset = (y * image.width + x) * 4;
            let pixel = image.bgra.get(offset..offset + 3)?;
            arc_color(pixel[2], pixel[1], pixel[0])
        };
        let mut samples = [0; 3];
        for radius in [45.0, 47.5, 50.0, 52.5, 54.0] {
            if let Some(element) = sample(radius) {
                samples[element as usize] += 1;
                if samples[element as usize] == 3 {
                    // Check the radial contrast to reject a uniformly colored background.
                    if sample(37.0) != Some(element) || sample(60.0) != Some(element) {
                        *sector = Some(element);
                    }
                    break;
                }
            }
        }
    }

    // Require a nearly continuous ring of one element, allowing a white tick
    // mark to cover an isolated sector but rejecting partial or mixed rings.
    let element = sectors.iter().flatten().next().copied()?;
    let gaps = sectors.iter().filter(|sector| sector.is_none()).count();
    (gaps <= 5
        && sectors
            .iter()
            .enumerate()
            .all(|(index, sector)| match sector {
                Some(found) => *found == element,
                None => sectors[(index + 1) % SECTORS] == Some(element),
            }))
    .then_some(element)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ring(width: usize, height: usize, partial: bool, colors: ([u8; 3], [u8; 3])) -> Image {
        let mut image = Image {
            width,
            height,
            bgra: vec![0; width * height * 4],
        };
        let scale = height as f32 / 2160.0;
        let cx = width as f32 / 2.0 - 426.0 * scale;
        let cy = 2005.0 * scale;
        for y in (cy as usize - 60)..(cy as usize + 60).min(height) {
            for x in cx as usize - 60..cx as usize + 60 {
                let dx = x as f32 - cx;
                let dy = y as f32 - cy;
                if !(45.0 * scale..=54.0 * scale).contains(&dx.hypot(dy)) || (partial && dx > 0.0) {
                    continue;
                }
                let color = if dy < 0.0 { colors.0 } else { colors.1 };
                let start = (y * width + x) * 4;
                image.bgra[start..start + 3].copy_from_slice(&color);
            }
        }
        image
    }

    #[test]
    fn concerto_requires_a_complete_ring_of_one_supported_element() {
        for (color, element) in [
            ([110, 206, 220], Element::Spectro),
            ([90, 115, 215], Element::Fusion),
            ([228, 165, 78], Element::Glacio),
        ] {
            for (width, height) in [(1920, 1080), (1280, 720)] {
                assert_eq!(
                    full_concerto(&ring(width, height, false, (color, color))),
                    Some(element)
                );
                assert_eq!(
                    full_concerto(&ring(width, height, true, (color, color))),
                    None
                );
            }
        }
        assert_eq!(
            full_concerto(&ring(1920, 1080, false, ([90, 115, 215], [110, 206, 220]))),
            None
        );
        assert_eq!(
            full_concerto(&ring(1920, 1080, false, ([170; 3], [170; 3]))),
            None
        );
        let plain_background = Image {
            width: 1280,
            height: 720,
            bgra: [228, 165, 78, 255].repeat(1280 * 720),
        };
        assert_eq!(full_concerto(&plain_background), None);
    }
}
