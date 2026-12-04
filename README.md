# iconlets

A Rust library for tiny Wayland status programs that live as a minimized
window, showing their status through the window's icon and title — the
Wayland take on X11 utils like [xbatticon](https://github.com/jcs/xbatticon)
and [xcalicon](https://github.com/jcs/xcalicon). Think of it as the equivalent
to [dockapps](https://www.dockapps.net/) for desktops with icons. Used by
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
        tooltip: format!("{greeting}, world!"),
    });
}
```

`run` asks for the `Status` at startup and then once per interval (a second
by default, aligned to the wall clock; see `Iconlet::interval`), and updates
the title, icon and tooltip when they changed (the tooltip shows with
xx-iconlet-v1 only; leave it empty for none). Everything else is handled here:

* the icon is set through
  [`xdg-toplevel-icon-v1`](https://wayland.app/protocols/xdg-toplevel-icon-v1)
  at every size and output scale the compositor asks for (without it, only
  the title shows the status);
* the window is declared an iconlet through
  [xx-iconlet-v1](#the-xx-iconlet-v1-protocol) where the compositor has it;
  otherwise it asks to be minimized after mapping and whenever it's
  activated again, and to be left out of window switchers through KDE's
  `org_kde_plasma_shell` where available, since Wayland has no initial
  iconic state;
* `parse_args` handles the standard `-w` (normal window) and `-d display`
  options getopt-style, alongside the iconlet's own;
* `on_activate` lets the iconlet respond when the user activates its icon
  (with xx-iconlet-v1 only), for example by highlighting it for a moment:
  the handler says when to update again for the highlight to end.

Icons are drawn with `Image`, a minimal ARGB image made for porting X11
icons and dockapps:

* `from_xpm` / `include_xpm!` read XPM pixmaps, and `from_xpm_with`
  overrides symbolic colors (`s Back0`), like `XpmColorSymbol`;
* `copy_area` works like `XCopyArea` from a parts pixmap, `blit` draws with
  transparency, and `fill_rect`, `crop` and `scaled` do what they say;
* `premultiplied` resizes an image for a `wl_shm` buffer, the way icons are
  offered (see below);
* `draw_text` writes in the X11 `5x8` fixed font, positioned by baseline like
  `XDrawString`;
* `to_pam` saves an image for a look at it from tests.

`parse_color` reads X11 color specifications (`red`, `#RRGGBB`,
`rgb:RR/GG/BB`, …) for color options.

Icons are offered at the sizes the compositor asks for: shrunk by area
averaging, so that thin lines and small digits fade rather than vanish, and
grown by repeating pixels, which keeps pixel art crisp.

## The xx-iconlet-v1 protocol

`protocol/xx-iconlet-v1.xml` is a draft of a Wayland protocol made for
iconlets, and `iconlets::protocol` has its client bindings. With it a
client can

* declare its window an iconlet (`set_iconlet`): the compositor keeps it
  minimized from the start instead of being asked to after mapping, never
  restores it (activating its icon sends `activate`, with an xdg-activation
  token for a window the client may open in response), leaves it out of
  window lists and switchers, and gives its icon a stable place ahead of
  other minimized windows;
* learn where its window's icon is shown (`icon_geometry`, `icon_hidden`),
  for icons that relate to the rest of the screen, like eyes following the
  pointer;
* draw the icon with a `wl_surface` of its own (`get_icon_surface`),
  updated at will and paced by frame callbacks, instead of handing the
  compositor a new immutable xdg-toplevel-icon for every change;
* give the icon a tooltip (`set_tooltip`, UTF-8 text of
  one or more lines) and a menu (`create_menu`, `set_menu`) of actions,
  checkboxes and radio buttons, whose picked items come back as
  `menu_action`, and hear when the user selects the icon (`selected`,
  `deselected`).

The generated bindings use the `bitflags` crate, for the menu items' state.

[Canoe](https://github.com/roblillack/canoe) implements it. As a draft, it
may still change incompatibly, and the bindings with it. `Iconlet::run`
declares its window an iconlet with it (unless `-w` asks for a normal
window); [wspeyes](https://github.com/roblillack/wspeyes) use the icon's
position and surface.

## License

MIT
