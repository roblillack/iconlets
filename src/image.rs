//! A tiny ARGB image type, with just enough operations to compose icons from
//! XPM pixmaps.

use std::fmt;

use crate::{font, parse_color};

/// Alpha bits of an opaque [`Image`] pixel.
pub const OPAQUE: u32 = 0xFF00_0000;

/// A `0xAARRGGBB` image, row-major.
///
/// Pixels are either fully transparent (alpha 0) or opaque; drawing treats
/// any non-zero alpha as opaque.
#[derive(Clone, PartialEq, Eq)]
pub struct Image {
    /// Width in pixels.
    pub width: usize,
    /// Height in pixels.
    pub height: usize,
    /// The `width * height` pixels, row by row from the top left.
    pub pixels: Vec<u32>,
}

impl fmt::Debug for Image {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Image({}x{})", self.width, self.height)
    }
}

impl Image {
    /// A fully transparent image.
    pub fn new(width: usize, height: usize) -> Self {
        Image {
            width,
            height,
            pixels: vec![0; width * height],
        }
    }

    /// Parses an XPM pixmap, as found in X11 programs' `.xpm` files.
    ///
    /// Colors come from the `c` (color) key: `None` or anything
    /// [`parse_color`](crate::parse_color) understands. See
    /// [`include_xpm!`](crate::include_xpm) for embedding one.
    pub fn from_xpm(src: &str) -> Result<Image, String> {
        Self::from_xpm_with(src, &[])
    }

    /// Like [`from_xpm`](Self::from_xpm), but colors with a symbolic name
    /// (`s` key) listed in `symbols` get the given `0xAARRGGBB` color
    /// instead, like `XpmColorSymbol` overrides.
    pub fn from_xpm_with(src: &str, symbols: &[(&str, u32)]) -> Result<Image, String> {
        // Every relevant line is a C string literal; take what's between the quotes.
        let mut lines = src.lines().filter_map(|l| {
            let start = l.find('"')?;
            let end = l.rfind('"')?;
            (end > start).then(|| &l[start + 1..end])
        });

        let header = lines.next().ok_or("missing header")?;
        let nums: Vec<usize> = header
            .split_whitespace()
            .take(4)
            .map(|n| n.parse().map_err(|_| format!("bad header {header:?}")))
            .collect::<Result<_, _>>()?;
        let [width, height, ncolors, cpp] = nums[..] else {
            return Err(format!("bad header {header:?}"));
        };

        let mut colors: Vec<(&str, u32)> = Vec::with_capacity(ncolors);
        for _ in 0..ncolors {
            let line = lines.next().ok_or("missing color")?;
            let key = line.get(..cpp).ok_or("short color line")?;
            // Pairs of key (c, s, m, g4, g) and value, which may contain spaces.
            let mut values: Vec<(&str, String)> = Vec::new();
            for word in line[cpp..].split_whitespace() {
                match (values.last_mut(), word) {
                    (_, "c" | "s" | "m" | "g4" | "g") => values.push((word, String::new())),
                    (Some((_, value)), _) => {
                        if !value.is_empty() {
                            value.push(' ');
                        }
                        value.push_str(word);
                    }
                    (None, _) => return Err(format!("bad color line {line:?}")),
                }
            }
            let get = |k| values.iter().find(|(key, _)| *key == k).map(|(_, v)| v);
            let symbol = get("s").and_then(|s| symbols.iter().find(|(name, _)| name == s));
            let argb = match (symbol, get("c")) {
                (Some(&(_, argb)), _) => argb,
                (None, Some(c)) if c.eq_ignore_ascii_case("none") => 0,
                (None, Some(c)) => parse_color(c).ok_or_else(|| format!("bad color {c:?}"))?,
                (None, None) => return Err(format!("no c color in {line:?}")),
            };
            colors.push((key, argb));
        }

        let mut img = Image::new(width, height);
        for y in 0..height {
            let row = lines.next().ok_or("missing pixel row")?;
            for x in 0..width {
                let key = row.get(x * cpp..(x + 1) * cpp).ok_or("short pixel row")?;
                let &(_, argb) = colors
                    .iter()
                    .find(|(k, _)| *k == key)
                    .ok_or_else(|| format!("unknown pixel {key:?}"))?;
                img.pixels[y * width + x] = argb;
            }
        }
        Ok(img)
    }

    /// Nearest-neighbour scale to `w`x`h`.
    pub fn scaled(&self, w: usize, h: usize) -> Image {
        if (w, h) == (self.width, self.height) {
            return self.clone();
        }
        let mut out = Image::new(w, h);
        for y in 0..h {
            let sy = y * self.height / h;
            for x in 0..w {
                let sx = x * self.width / w;
                out.pixels[y * w + x] = self.pixels[sy * self.width + sx];
            }
        }
        out
    }

    /// Pixels premultiplied for `wl_shm`'s ARGB8888, resized to `w`x`h`:
    /// area-averaged when shrinking, so thin lines and small digits fade
    /// rather than vanish, and nearest-neighbour when growing, which keeps
    /// pixel art crisp.
    pub fn premultiplied(&self, w: usize, h: usize) -> Vec<u32> {
        fn premultiply(p: u32) -> u32 {
            let a = p >> 24;
            let ch = |shift: u32| ((p >> shift & 0xFF) * a + 127) / 255;
            a << 24 | ch(16) << 16 | ch(8) << 8 | ch(0)
        }
        if w >= self.width || h >= self.height || self.width == 0 || self.height == 0 {
            return self
                .scaled(w, h)
                .pixels
                .into_iter()
                .map(premultiply)
                .collect();
        }

        // Box filter: each destination pixel covers a (fractional) block of
        // source pixels; sum them weighted by how much of each it covers.
        let spans = |dst: usize, src: usize| -> Vec<Vec<(usize, f32)>> {
            let ratio = src as f32 / dst as f32;
            (0..dst)
                .map(|d| {
                    let (lo, hi) = (d as f32 * ratio, (d + 1) as f32 * ratio);
                    (lo as usize..(hi.ceil() as usize).min(src))
                        .map(|s| (s, (hi.min(s as f32 + 1.0) - lo.max(s as f32)) / ratio))
                        .collect()
                })
                .collect()
        };
        let (xs, ys) = (spans(w, self.width), spans(h, self.height));
        let mut out = Vec::with_capacity(w * h);
        for ys in &ys {
            for xs in &xs {
                let mut sum = [0f32; 4];
                for &(sy, wy) in ys {
                    for &(sx, wx) in xs {
                        let p = self.pixels[sy * self.width + sx];
                        let a = (p >> 24) as f32 / 255.0;
                        let wt = wx * wy;
                        sum[0] += a * wt;
                        for (i, shift) in [16, 8, 0].into_iter().enumerate() {
                            sum[i + 1] += (p >> shift & 0xFF) as f32 * a * wt;
                        }
                    }
                }
                let ch = |v: f32| (v.round() as u32).min(255);
                out.push(
                    ch(sum[0] * 255.0) << 24 | ch(sum[1]) << 16 | ch(sum[2]) << 8 | ch(sum[3]),
                );
            }
        }
        out
    }

    /// The `w`x`h` area at (`x`, `y`) as a new image; parts outside this
    /// image are transparent.
    pub fn crop(&self, x: isize, y: isize, w: usize, h: usize) -> Image {
        let mut out = Image::new(w, h);
        out.blit(self, -x, -y);
        out
    }

    /// Fills the `w`x`h` rectangle at (`x`, `y`) with `color`
    /// (`0xAARRGGBB`), clipping at the edges.
    pub fn fill_rect(&mut self, x: isize, y: isize, w: usize, h: usize, color: u32) {
        let clip = |v: isize, len: usize, max: usize| {
            let lo = v.clamp(0, max as isize) as usize;
            let hi = (v + len as isize).clamp(0, max as isize) as usize;
            lo..hi
        };
        let xs = clip(x, w, self.width);
        for y in clip(y, h, self.height) {
            self.pixels[y * self.width..][xs.clone()].fill(color);
        }
    }

    /// Draws `text` in the X11 `5x8` fixed font (printable ASCII; anything
    /// else shows as `?`) in `color`, with the baseline at `y` and the first
    /// glyph's left edge at `x`, as `XDrawString` would. Glyphs are 5 pixels
    /// wide and reach 7 pixels above and 1 below the baseline.
    pub fn draw_text(&mut self, x: isize, y: isize, text: &str, color: u32) {
        let top = y - font::ASCENT as isize;
        for (i, ch) in text.chars().enumerate() {
            let ch = if (' '..='~').contains(&ch) { ch } else { '?' };
            let glyph = &font::GLYPHS[ch as usize - ' ' as usize];
            let left = x + (i * font::WIDTH) as isize;
            for (row, bits) in glyph.iter().enumerate() {
                for col in 0..font::WIDTH {
                    if bits >> (font::WIDTH - 1 - col) & 1 != 0 {
                        self.fill_rect(left + col as isize, top + row as isize, 1, 1, color);
                    }
                }
            }
        }
    }

    /// Draws `src` with its top-left corner at (`x`, `y`), skipping
    /// transparent pixels and clipping at the edges.
    pub fn blit(&mut self, src: &Image, x: isize, y: isize) {
        for sy in 0..src.height {
            let dy = y + sy as isize;
            if dy < 0 || dy >= self.height as isize {
                continue;
            }
            for sx in 0..src.width {
                let dx = x + sx as isize;
                if dx < 0 || dx >= self.width as isize {
                    continue;
                }
                let p = src.pixels[sy * src.width + sx];
                if p & OPAQUE != 0 {
                    self.pixels[dy as usize * self.width + dx as usize] = p;
                }
            }
        }
    }

    /// Copies the `w`x`h` area at (`sx`, `sy`) of `src` to (`dx`, `dy`),
    /// overwriting what is there, except that pixels transparent in `self`
    /// stay transparent (like X11 copying onto a pixmap that is later shown
    /// through its original mask). Clips at the edges of both images.
    #[allow(clippy::too_many_arguments)]
    pub fn copy_area(
        &mut self,
        src: &Image,
        sx: usize,
        sy: usize,
        w: usize,
        h: usize,
        dx: usize,
        dy: usize,
    ) {
        let w = w
            .min(src.width.saturating_sub(sx))
            .min(self.width.saturating_sub(dx));
        let h = h
            .min(src.height.saturating_sub(sy))
            .min(self.height.saturating_sub(dy));
        for y in 0..h {
            for x in 0..w {
                let dst = &mut self.pixels[(dy + y) * self.width + dx + x];
                if *dst & OPAQUE != 0 {
                    *dst = src.pixels[(sy + y) * src.width + sx + x];
                }
            }
        }
    }

    /// The image centered on a transparent square canvas, as icons must be.
    pub(crate) fn squared(&self) -> Image {
        let side = self.width.max(self.height);
        if (self.width, self.height) == (side, side) {
            return self.clone();
        }
        let mut out = Image::new(side, side);
        out.blit(
            self,
            ((side - self.width) / 2) as isize,
            ((side - self.height) / 2) as isize,
        );
        out
    }

    /// Encodes the image as a PAM (`P7`, RGB_ALPHA) file, handy for looking
    /// at rendered icons from tests.
    pub fn to_pam(&self) -> Vec<u8> {
        let mut out = format!(
            "P7\nWIDTH {}\nHEIGHT {}\nDEPTH 4\nMAXVAL 255\nTUPLTYPE RGB_ALPHA\nENDHDR\n",
            self.width, self.height
        )
        .into_bytes();
        for p in &self.pixels {
            out.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, *p as u8, (p >> 24) as u8]);
        }
        out
    }
}

/// Embeds an XPM file and parses it into an [`Image`] (at run time, panicking
/// if it's malformed). The path is relative to the invoking source file, as
/// with [`include_str!`].
///
/// ```ignore
/// let calendar: iconlets::Image = iconlets::include_xpm!("../icons/calendar.xpm");
/// ```
#[macro_export]
macro_rules! include_xpm {
    ($path:literal) => {
        $crate::Image::from_xpm(::core::include_str!($path))
            .unwrap_or_else(|e| ::core::panic!("bad XPM {}: {e}", $path))
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    const XPM: &str = r#"/* XPM */
static char * test_xpm[] = {
"3 2 3 1",
" 	c None",
".	c #FF0000",
"+	c #00ff00",
". +",
"++."};
"#;

    const R: u32 = 0xFFFF_0000;
    const G: u32 = 0xFF00_FF00;

    #[test]
    fn parses_xpm() {
        let img = Image::from_xpm(XPM).unwrap();
        assert_eq!((img.width, img.height), (3, 2));
        assert_eq!(img.pixels, [R, 0, G, G, G, R]);
    }

    #[test]
    fn rejects_bad_xpm() {
        assert!(Image::from_xpm("").is_err());
        assert!(Image::from_xpm(&XPM.replace("#00ff00", "nosuchcolor")).is_err());
        assert!(Image::from_xpm(&XPM.replace("\"++.\"", "\"++\"")).is_err());
    }

    #[test]
    fn copy_area_keeps_mask_and_clips() {
        let mut img = Image::from_xpm(XPM).unwrap();
        let src = Image {
            width: 2,
            height: 2,
            pixels: vec![1, 2, 3, 4],
        };
        img.copy_area(&src, 0, 0, 2, 2, 1, 1);
        assert_eq!(img.pixels, [R, 0, G, G, 1, 2]);
    }

    #[test]
    fn squared_centers() {
        let img = Image::from_xpm(XPM).unwrap().squared();
        assert_eq!((img.width, img.height), (3, 3));
        assert_eq!(img.pixels, [R, 0, G, G, G, R, 0, 0, 0]);
    }

    #[test]
    fn xpm_symbols_and_names() {
        let src = XPM.replace("c #FF0000", "c #FF0000 s Back0");
        let plain = Image::from_xpm(&src).unwrap();
        assert_eq!(plain.pixels[0], R);
        let img = Image::from_xpm_with(&src, &[("Back0", 0xFF123456)]).unwrap();
        assert_eq!(img.pixels[0], 0xFF123456);
        assert_eq!(img.pixels[1], 0);

        // Color names may contain spaces. light sea green comes from
        // rgb.txt, which may not be installed; the error then shows that the
        // whole name was read.
        let named = src.replace("c #00ff00", "c light sea green");
        match parse_color("light sea green") {
            Some(_) => assert_eq!(Image::from_xpm(&named).unwrap().pixels[2], 0xFF20B2AA),
            None => assert_eq!(
                Image::from_xpm(&named).unwrap_err(),
                "bad color \"light sea green\""
            ),
        }
    }

    #[test]
    fn fill_and_crop_clip() {
        let mut img = Image::new(3, 2);
        img.fill_rect(-1, 1, 3, 5, R);
        assert_eq!(img.pixels, [0, 0, 0, R, R, 0]);
        let c = img.crop(1, 0, 3, 3);
        assert_eq!(c.pixels, [0, 0, 0, R, 0, 0, 0, 0, 0]);
    }

    #[test]
    fn draws_text_on_the_baseline() {
        let mut img = Image::new(12, 10);
        img.draw_text(1, 8, "1!?", R);
        let rows: Vec<String> = (0..10)
            .map(|y| {
                (0..12)
                    .map(|x| {
                        if img.pixels[y * 12 + x] == R {
                            '#'
                        } else {
                            '.'
                        }
                    })
                    .collect()
            })
            .collect();
        // Clipped at the right edge, where only the empty first column of
        // the '?' fits.
        assert_eq!(
            rows,
            [
                "............",
                "............",
                "...#....#...",
                "..##....#...",
                "...#....#...",
                "...#....#...",
                "...#........",
                "..###...#...",
                "............",
                "............",
            ]
        );
    }

    #[test]
    fn draws_unknown_characters_as_question_marks() {
        let (mut a, mut b) = (Image::new(5, 8), Image::new(5, 8));
        a.draw_text(0, 7, "\u{e9}", R);
        b.draw_text(0, 7, "?", R);
        assert_eq!(a, b);
        assert_ne!(a, Image::new(5, 8));
    }

    #[test]
    fn shrinking_averages_and_premultiplies() {
        let img = Image {
            width: 2,
            height: 2,
            pixels: vec![0xFFFF_FFFF, 0, 0xFF00_0000, 0xFFFF_FFFF],
        };
        // Three opaque pixels (two white, one black) and a transparent one.
        assert_eq!(img.premultiplied(1, 1), [0xBF80_8080]);
        // A thin line survives shrinking by a non-integer factor.
        let mut line = Image::new(4, 4);
        line.fill_rect(0, 1, 4, 1, R);
        let small = line.premultiplied(3, 3);
        assert!(small.iter().all(|&p| p >> 16 & 0xFF == p >> 24));
        assert!((0..3).all(|x| (0..3).any(|y| small[y * 3 + x] != 0)));
        // Growing stays crisp.
        assert_eq!(img.premultiplied(4, 4)[..2], [0xFFFF_FFFF, 0xFFFF_FFFF]);
        assert_eq!(img.premultiplied(4, 4)[2], 0);
    }
}
