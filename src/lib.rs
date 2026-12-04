//! Tiny Wayland status programs that live as a minimized window, showing
//! their status through the window's icon and title — like X11 programs such
//! as xbatticon and xcalicon or Window Maker dockapps, which wbatticon,
//! wcalicon, wcpuload and wnet port.
//!
//! An iconlet only says what to show; this crate does the rest:
//!
//! ```no_run
//! use iconlets::{Iconlet, Image, Status};
//!
//! let mut greeting = String::from("Hello");
//! let iconlet = Iconlet::new("whello").parse_args("g:", "[-g greeting]", |_, g| {
//!     greeting = g.to_owned();
//!     true
//! });
//! let icon = Image::new(64, 64); // or iconlets::include_xpm!("hello.xpm")
//! iconlet.run(move || Status {
//!     title: greeting.clone(),
//!     icon: icon.clone(),
//!     tooltip: format!("{greeting}, world!"),
//! });
//! ```
//!
//! [`Iconlet::run`] asks for the [`Status`] at startup and then once per
//! [interval](Iconlet::interval), and updates the window title, icon and
//! tooltip when they changed. The icon is set through the `xdg-toplevel-icon-v1` protocol,
//! and offered at every size and scale the compositor asks for (shrunk by
//! area averaging, grown by pixel replication).
//!
//! Icons are drawn with [`Image`], which reads XPM pixmaps and has the few
//! drawing operations X11 icons and dockapps need, including text in the X11
//! `5x8` font; [`parse_color`] reads X11 color names for color options.
//!
//! Where the compositor has [`xx-iconlet-v1`](protocol), the window is
//! declared an iconlet: the compositor keeps it minimized from the start,
//! never shows it and leaves it out of window lists and switchers.
//! Otherwise, since Wayland has no initial iconic state and clients can
//! neither refuse being restored nor see that they're minimized, iconlets ask
//! to be minimized right after their window is mapped, and again whenever it
//! gets activated (which restoring it does), and to be left out of window
//! switchers through KDE's `org_kde_plasma_shell` where available. The window
//! itself shows the icon centered on white.

#![warn(missing_docs)]

mod args;
mod color;
mod font;
mod image;
pub mod protocol;
mod wayland;

use std::cell::RefCell;
use std::fmt::{self, Debug, Display};
use std::process::exit;
use std::rc::Rc;
use std::time::Duration;

pub use color::parse_color;
pub use image::{Image, OPAQUE};

/// What an iconlet shows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Status {
    /// The window title.
    pub title: String,
    /// The window icon. Non-square images are centered on a transparent
    /// square.
    pub icon: Image,
    /// The icon's tooltip, of one or more lines, or empty for none. Only
    /// compositors with [`xx-iconlet-v1`](protocol) show it, and only for a
    /// minimized iconlet (not with `-w`).
    pub tooltip: String,
}

/// Handles the user activating the icon; see [`Iconlet::on_activate`].
type ActivateHandler = Rc<RefCell<dyn FnMut() -> Option<Duration>>>;

/// Configures and runs an iconlet.
#[derive(Clone)]
pub struct Iconlet {
    app_id: String,
    display: Option<String>,
    minimized: bool,
    interval: Duration,
    on_activate: Option<ActivateHandler>,
}

impl Debug for Iconlet {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Iconlet")
            .field("app_id", &self.app_id)
            .field("display", &self.display)
            .field("minimized", &self.minimized)
            .field("interval", &self.interval)
            .field("on_activate", &self.on_activate.is_some())
            .finish()
    }
}

impl Iconlet {
    /// An iconlet with the given Wayland app id, which also serves as its
    /// name in messages. By default it stays minimized, uses the display from
    /// `$WAYLAND_DISPLAY` and updates every second.
    pub fn new(app_id: impl Into<String>) -> Self {
        Iconlet {
            app_id: app_id.into(),
            display: None,
            minimized: true,
            interval: Duration::from_secs(1),
            on_activate: None,
        }
    }

    /// Connects to this Wayland display socket instead of `$WAYLAND_DISPLAY`.
    pub fn display(mut self, display: impl Into<String>) -> Self {
        self.display = Some(display.into());
        self
    }

    /// Whether to keep minimizing the window and leave it out of window
    /// switchers (the default), or behave like a normal window.
    pub fn minimized(mut self, minimized: bool) -> Self {
        self.minimized = minimized;
        self
    }

    /// How often to update. Updates happen just after each multiple of the
    /// interval on the wall clock, so an interval of a second updates right
    /// after each second ticks over.
    ///
    /// # Panics
    ///
    /// If `interval` is zero.
    pub fn interval(mut self, interval: Duration) -> Self {
        assert!(!interval.is_zero(), "iconlet interval must not be zero");
        self.interval = interval;
        self
    }

    /// Calls `handler` when the user activates the icon, for example by
    /// double-clicking it, and then updates the status right away.
    /// `handler` returns how long until the status should be updated once
    /// more, for a response that wears off before the next regular update,
    /// or `None`.
    ///
    /// Only compositors with [`xx-iconlet-v1`](protocol) say when the icon
    /// is activated, and only for a minimized iconlet (not with `-w`).
    pub fn on_activate(mut self, handler: impl FnMut() -> Option<Duration> + 'static) -> Self {
        self.on_activate = Some(Rc::new(RefCell::new(handler)));
        self
    }

    /// Parses the command line, getopt-style.
    ///
    /// The standard options are handled here: `-d display` (see
    /// [`display`](Self::display)) and `-w` (behave like a normal window, see
    /// [`minimized`](Self::minimized)). Further options are declared in
    /// `spec`, a getopt(3) option string such as `"i:"`, and passed to
    /// `handle` along with their argument (`""` for options without one),
    /// which returns whether it was valid. `usage` describes them for the
    /// usage message, e.g. `"[-i interval]"`.
    ///
    /// On errors this prints the usage message and exits.
    ///
    /// # Panics
    ///
    /// If `spec` declares `w` or `d`.
    pub fn parse_args(
        mut self,
        spec: &str,
        usage: &str,
        mut handle: impl FnMut(char, &str) -> bool,
    ) -> Self {
        assert!(
            !spec.contains(['w', 'd']),
            "-w and -d are handled by iconlets"
        );
        let ok = args::getopt(std::env::args().skip(1), &format!("wd:{spec}"), |c, v| {
            match c {
                'w' => self.minimized = false,
                'd' => self.display = Some(v.to_owned()),
                _ => return handle(c, v),
            }
            true
        });
        if !ok {
            let sep = if usage.is_empty() { "" } else { " " };
            eprintln!("usage: {} [-w] [-d display]{sep}{usage}", self.app_id);
            exit(1);
        }
        self
    }

    /// Prints `msg` prefixed with the app id and exits with status 1.
    pub fn die(&self, msg: impl Display) -> ! {
        eprintln!("{}: {msg}", self.app_id);
        exit(1);
    }

    /// Shows the iconlet, calling `status` at startup and then once per
    /// interval, until the window is closed.
    ///
    /// Exits with a message if setting up the Wayland connection fails. If
    /// the compositor lacks `xdg-toplevel-icon-v1`, it warns and runs with
    /// just the title.
    pub fn run(self, status: impl FnMut() -> Status + 'static) {
        wayland::run(self, Box::new(status));
    }
}
