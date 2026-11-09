//! X11-style color specifications.

use std::sync::OnceLock;

/// Parses a color the way X11's `XParseColor` does, into opaque
/// `0xAARRGGBB`:
///
/// * `#RGB`, `#RRGGBB`, `#RRRGGGBBB` or `#RRRRGGGGBBBB` (hex digits, of
///   which the most significant 8 bits are used),
/// * `rgb:R/G/B` with 1 to 4 hex digits each, scaled to the full range,
/// * color names such as `red` or `light sea green`, from the X11 `rgb.txt`
///   when installed (a few basic ones are always known).
pub fn parse_color(spec: &str) -> Option<u32> {
    let rgb = |r: u32, g: u32, b: u32| Some(0xFF00_0000 | r << 16 | g << 8 | b);
    let hex = |s: &str| {
        (!s.is_empty() && s.len() <= 4 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .then(|| u32::from_str_radix(s, 16).ok())
            .flatten()
    };

    if let Some(digits) = spec.strip_prefix('#') {
        let n = digits.len() / 3;
        if !(1..=4).contains(&n) || digits.len() != n * 3 || !digits.is_ascii() {
            return None;
        }
        // Keep the most significant 8 bits of each n-digit component.
        let ch = |i: usize| {
            let v = hex(&digits[i * n..(i + 1) * n])?;
            Some(if n == 1 { v << 4 } else { v >> ((n - 2) * 4) })
        };
        return rgb(ch(0)?, ch(1)?, ch(2)?);
    }

    if let Some(rest) = spec.strip_prefix("rgb:") {
        let mut parts = rest.split('/');
        let mut ch = || {
            let s = parts.next()?;
            let max = (1u32 << (4 * s.len())) - 1;
            Some((hex(s)? * 255 + max / 2) / max)
        };
        let (r, g, b) = (ch()?, ch()?, ch()?);
        return parts.next().is_none().then_some(()).and(rgb(r, g, b));
    }

    let key = name_key(spec);
    BASIC
        .iter()
        .find(|(name, _)| *name == key)
        .map(|&(_, c)| 0xFF00_0000 | c)
        .or_else(|| {
            rgb_txt()
                .iter()
                .find(|(name, _)| *name == key)
                .map(|&(_, c)| c)
        })
}

/// Color names compare case-insensitively, ignoring spaces.
fn name_key(name: &str) -> String {
    name.chars()
        .filter(|c| !c.is_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Always-available names, with X11's values.
const BASIC: &[(&str, u32)] = &[
    ("black", 0x000000),
    ("white", 0xFFFFFF),
    ("red", 0xFF0000),
    ("green", 0x00FF00),
    ("blue", 0x0000FF),
    ("yellow", 0xFFFF00),
    ("cyan", 0x00FFFF),
    ("magenta", 0xFF00FF),
    ("gray", 0xBEBEBE),
    ("grey", 0xBEBEBE),
    ("orange", 0xFFA500),
];

fn rgb_txt() -> &'static [(String, u32)] {
    static NAMES: OnceLock<Vec<(String, u32)>> = OnceLock::new();
    NAMES.get_or_init(|| {
        let text = [
            "/usr/share/X11/rgb.txt",
            "/etc/X11/rgb.txt",
            "/usr/lib/X11/rgb.txt",
        ]
        .iter()
        .find_map(|p| std::fs::read_to_string(p).ok())
        .unwrap_or_default();
        text.lines()
            .filter(|l| !l.starts_with('!'))
            .filter_map(|l| {
                let mut it = l.split_whitespace();
                let mut ch = || it.next()?.parse::<u32>().ok().filter(|&v| v <= 255);
                let (r, g, b) = (ch()?, ch()?, ch()?);
                let name: Vec<&str> = it.collect();
                (!name.is_empty()).then(|| {
                    (
                        name_key(&name.join(" ")),
                        0xFF00_0000 | r << 16 | g << 8 | b,
                    )
                })
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses() {
        let ok = |s, c: u32| assert_eq!(parse_color(s), Some(0xFF00_0000 | c), "{s}");
        ok("#123", 0x102030);
        ok("#6EC63B", 0x6EC63B);
        ok("#6e0c60370", 0x6EC637);
        ok("#6E6EC6C63B3B", 0x6EC63B);
        ok("rgb:6E/C6/3B", 0x6EC63B);
        ok("rgb:f/0/8", 0xFF0088);
        ok("rgb:ffff/0/7fff", 0xFF007F);
        ok("Red", 0xFF0000);
        ok("white", 0xFFFFFF);
        for bad in [
            "",
            "#",
            "#12",
            "#12345",
            "#xyz",
            "rgb:1/2",
            "rgb:1/2/3/4",
            "rgb:/1/2",
            "nosuch",
        ] {
            assert_eq!(parse_color(bad), None, "{bad}");
        }
    }

    #[test]
    fn uses_rgb_txt_when_installed() {
        if rgb_txt().is_empty() {
            return;
        }
        assert_eq!(parse_color("light sea green"), Some(0xFF20B2AA));
        assert_eq!(parse_color("LightSeaGreen"), Some(0xFF20B2AA));
    }
}
