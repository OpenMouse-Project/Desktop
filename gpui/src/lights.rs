pub type Region = &'static [(f32, f32)];
pub type Rgb = [u8; 3];

const G502_X_PLUS: Region = &[
    (0.318, 0.540),
    (0.352, 0.556),
    (0.398, 0.672),
    (0.500, 0.712),
    (0.618, 0.716),
    (0.664, 0.650),
    (0.690, 0.520),
    (0.740, 0.480),
    (0.735, 0.620),
    (0.706, 0.740),
    (0.716, 0.836),
    (0.670, 0.872),
    (0.640, 0.842),
    (0.632, 0.772),
    (0.480, 0.772),
    (0.362, 0.730),
    (0.322, 0.650),
];

pub fn region(picture: &str) -> Option<Region> {
    match picture {
        "logitech-g502-x-plus" => Some(G502_X_PLUS),
        _ => None,
    }
}

pub fn parse_hex(text: &str) -> Option<Rgb> {
    let digits = text.trim().trim_start_matches('#');
    if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let part = |at: usize| u8::from_str_radix(&digits[at..at + 2], 16).ok();
    match digits.len() {
        6 => Some([part(0)?, part(2)?, part(4)?]),
        3 => {
            let mut rgb = [0; 3];
            for (channel, digit) in rgb.iter_mut().zip(digits.chars()) {
                *channel = digit.to_digit(16)? as u8 * 17;
            }
            Some(rgb)
        }
        _ => None,
    }
}

pub fn hex([r, g, b]: Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hsv {
    pub hue: f32,
    pub saturation: f32,
    pub value: f32,
}

impl Hsv {
    pub fn of(rgb: Rgb) -> Self {
        let [r, g, b] = rgb.map(|c| f32::from(c) / 255.0);
        let (high, low) = (r.max(g).max(b), r.min(g).min(b));
        let spread = high - low;
        let sector = if spread == 0.0 {
            0.0
        } else if high == r {
            ((g - b) / spread).rem_euclid(6.0)
        } else if high == g {
            (b - r) / spread + 2.0
        } else {
            (r - g) / spread + 4.0
        };
        Self { hue: sector / 6.0, saturation: if high == 0.0 { 0.0 } else { spread / high }, value: high }
    }

    pub fn follow(self, rgb: Rgb) -> Self {
        let mut next = Self::of(rgb);
        if next.saturation == 0.0 {
            next.hue = self.hue;
        }
        if next.value == 0.0 {
            next.saturation = self.saturation;
        }
        next
    }

    pub fn rgb(self) -> Rgb {
        let part = |offset: f32| {
            let k = (offset + self.hue * 6.0).rem_euclid(6.0);
            let c = self.value - self.value * self.saturation * k.min(4.0 - k).clamp(0.0, 1.0);
            (c * 255.0).round() as u8
        };
        [part(5.0), part(3.0), part(1.0)]
    }

    pub fn pure(self) -> Rgb {
        Self { saturation: 1.0, value: 1.0, ..self }.rgb()
    }
}

pub fn field(pure: Rgb, width: u32, height: u32) -> image::RgbaImage {
    image::RgbaImage::from_fn(width, height, |x, y| {
        let saturation = x as f32 / (width - 1) as f32;
        let value = 1.0 - y as f32 / (height - 1) as f32;
        let [r, g, b] = pure.map(|c| ((255.0 - saturation * (255.0 - f32::from(c))) * value).round() as u8);
        image::Rgba([r, g, b, 255])
    })
}

pub fn rainbow(width: u32, height: u32) -> image::RgbaImage {
    image::RgbaImage::from_fn(width, height, |_, y| {
        let hue = 1.0 - y as f32 / (height - 1) as f32;
        let [r, g, b] = Hsv { hue, saturation: 1.0, value: 1.0 }.rgb();
        image::Rgba([r, g, b, 255])
    })
}

pub struct Strip {
    width: u32,
    height: u32,
    pixels: Vec<u8>,
    glow: Vec<(usize, f32, f32)>,
}

impl Strip {
    pub fn read(bytes: &[u8], region: Region) -> Option<Self> {
        let picture = image::load_from_memory(bytes).ok()?.into_rgba8();
        let (width, height) = picture.dimensions();
        let pixels = picture.into_raw();
        let mut glow = Vec::new();
        for (i, px) in pixels.chunks_exact(4).enumerate() {
            let (x, y) = (i as u32 % width, i as u32 / width);
            if px[3] == 0 || !inside(region, (x as f32 + 0.5) / width as f32, (y as f32 + 0.5) / height as f32) {
                continue;
            }
            let (low, high) = (px[0].min(px[1]).min(px[2]), px[0].max(px[1]).max(px[2]));
            let weight = ramp(6.0, 45.0, f32::from(high - low)).max(ramp(110.0, 170.0, f32::from(high)));
            if weight > 0.0 {
                glow.push((i * 4, weight, (f32::from(high) / 255.0).powf(0.6)));
            }
        }
        (!glow.is_empty()).then_some(Self { width, height, pixels, glow })
    }

    pub fn lit(&self, color: Rgb) -> Option<image::RgbaImage> {
        let mut pixels = self.pixels.clone();
        for &(at, weight, level) in &self.glow {
            for (part, wanted) in pixels[at..at + 3].iter_mut().zip(color) {
                *part = (f32::from(*part) * (1.0 - weight) + f32::from(wanted) * level * weight).round() as u8;
            }
        }
        image::RgbaImage::from_raw(self.width, self.height, pixels)
    }
}

fn ramp(from: f32, to: f32, value: f32) -> f32 {
    ((value - from) / (to - from)).clamp(0.0, 1.0)
}

fn inside(region: Region, x: f32, y: f32) -> bool {
    let mut hit = false;
    let mut last = region[region.len() - 1];
    for &point in region {
        if (point.1 > y) != (last.1 > y) && x < (last.0 - point.0) * (y - point.1) / (last.1 - point.1) + point.0 {
            hit = !hit;
        }
        last = point;
    }
    hit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_color_is_read_with_or_without_the_hash() {
        assert_eq!(parse_hex("#FF00D8"), Some([255, 0, 216]));
        assert_eq!(parse_hex(" ff00d8 "), Some([255, 0, 216]));
        assert_eq!(parse_hex("f0a"), Some([255, 0, 170]));
        for wrong in ["", "#", "ff00d", "ff00d8ff", "gg0000", "ä0000"] {
            assert_eq!(parse_hex(wrong), None, "{wrong}");
        }
        assert_eq!(hex([255, 0, 216]), "#ff00d8");
    }

    #[test]
    fn every_color_survives_the_way_through_the_field() {
        for r in (0..=255).step_by(15) {
            for g in (0..=255).step_by(15) {
                for b in (0..=255).step_by(15) {
                    let rgb = [r as u8, g as u8, b as u8];
                    assert_eq!(Hsv::of(rgb).rgb(), rgb);
                }
            }
        }
    }

    #[test]
    fn black_and_grey_keep_the_place_in_the_field() {
        let pink = Hsv::of([255, 0, 216]);
        let black = pink.follow([0, 0, 0]);
        assert_eq!((black.hue, black.saturation, black.value), (pink.hue, 1.0, 0.0));
        let grey = pink.follow([128, 128, 128]);
        assert_eq!((grey.hue, grey.saturation), (pink.hue, 0.0));
        assert_eq!(black.pure(), pink.pure());
    }

    #[test]
    fn the_field_and_the_bar_show_what_a_click_picks() {
        let pink = Hsv::of([255, 0, 216]);
        let shown = field(pink.pure(), 101, 101);
        for (x, y) in [(0, 0), (100, 0), (50, 25), (100, 100), (80, 60)] {
            let picked = Hsv { saturation: x as f32 / 100.0, value: 1.0 - y as f32 / 100.0, ..pink }.rgb();
            let [r, g, b, _] = shown.get_pixel(x, y).0;
            for (seen, wanted) in [r, g, b].into_iter().zip(picked) {
                assert!(seen.abs_diff(wanted) <= 1, "{x} {y}");
            }
        }
        let bar = rainbow(1, 7);
        assert_eq!([0, 1, 3, 4, 6].map(|y| hex([bar.get_pixel(0, y)[0], bar.get_pixel(0, y)[1], bar.get_pixel(0, y)[2]])), ["#ff0000", "#ff00ff", "#00ffff", "#00ff00", "#ff0000"]);
    }

    #[test]
    fn only_the_strip_takes_the_color() {
        let mut picture = image::RgbaImage::from_pixel(100, 100, image::Rgba([40, 40, 40, 255]));
        picture.put_pixel(55, 74, image::Rgba([120, 200, 255, 255]));
        picture.put_pixel(50, 15, image::Rgba([60, 220, 120, 255]));
        let mut bytes = std::io::Cursor::new(Vec::new());
        picture.write_to(&mut bytes, image::ImageFormat::Png).unwrap();
        let strip = Strip::read(bytes.get_ref(), region("logitech-g502-x-plus").unwrap()).unwrap();
        let lit = strip.lit([255, 0, 216]).unwrap();
        assert_eq!(lit.get_pixel(55, 74).0, [255, 0, 216, 255]);
        assert_eq!(lit.get_pixel(50, 15).0, [60, 220, 120, 255]);
        assert_eq!(lit.get_pixel(54, 74).0, [40, 40, 40, 255]);
        assert!(region("logitech-g502-x").is_none());
    }
}
