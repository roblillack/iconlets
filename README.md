# iconlets

A Rust library for tiny Wayland status programs that live as a minimized
window, showing their status through the window's icon and title — the
Wayland take on X11 utils like [xbatticon](https://github.com/jcs/xbatticon)
and [xcalicon](https://github.com/jcs/xcalicon). Think of it as the equivalent
to dockapps for desktops with icons. Used by
[wbatticon](https://github.com/roblillack/wbatticon),
[wcalicon](https://github.com/roblillack/wcalicon),
[wcpuload](https://github.com/roblillack/wcpuload),
[wspeyes](https://github.com/roblillack/wspeyes), and
[wnet](https://github.com/roblillack/wnet).

An iconlet only says what to show:

```rust
use iconlets::{include_xpm, Iconlet, Status};

fn main() {
    let mut greeting = String::from("Hello");
    let iconlet = Iconlet::new("whello").parse_args("g:", "[-g greeting]", |_, g| {
        greeting = g.to_owned();
        true
    });
    let icon = include_xpm!("../icons/hello.xpm");
    iconlet.run(move || Status {
        title: greeting.clone(),
        icon: icon.clone(),
    });
}
```

`run` asks for the `Status` at startup and then once per interval (a second
by default, aligned to the wall clock; see `Iconlet::interval`), and updates
the title and icon when they changed. Everything else is handled here:

* the icon is set through
  [`xdg-toplevel-icon-v1`](https://wayland.app/protocols/xdg-toplevel-icon-v1)
  at every size and output scale the compositor asks for (without it, only
  the title shows the status);
* the window asks to be minimized after mapping and whenever it's activated
  again, and to be left out of window switchers through KDE's
  `org_kde_plasma_shell` where available, since Wayland has no initial
  iconic state;
* `parse_args` handles the standard `-w` (normal window) and `-d display`
  options getopt-style, alongside the iconlet's own.

Icons are drawn with `Image`, a minimal ARGB image made for porting X11
icons and dockapps:

* `from_xpm` / `include_xpm!` read XPM pixmaps, and `from_xpm_with`
  overrides symbolic colors (`s Back0`), like `XpmColorSymbol`;
* `copy_area` works like `XCopyArea` from a parts pixmap, `blit` draws with
  transparency, and `fill_rect`, `crop` and `scaled` do what they say;
* `draw_text` writes in the X11 `5x8` fixed font, positioned by baseline like
  `XDrawString`;
* `to_pam` saves an image for a look at it from tests.

`parse_color` reads X11 color specifications (`red`, `#RRGGBB`,
`rgb:RR/GG/BB`, …) for color options.

Icons are offered at the sizes the compositor asks for: shrunk by area
averaging, so that thin lines and small digits fade rather than vanish, and
grown by repeating pixels, which keeps pixel art crisp.

## License

MIT
