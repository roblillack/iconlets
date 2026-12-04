//! Client side of `xx-iconlet-v1` (see `protocol/xx-iconlet-v1.xml`): where a
//! minimized window's icon is, drawing it with a surface, and declaring a
//! window an iconlet, the icon's tooltip and menu, and whether it is
//! selected.
//!
//! The protocol is a draft, implemented by [Canoe](https://github.com/roblillack/canoe)
//! so far. It may still change incompatibly, and these bindings with it.

#![allow(missing_docs, clippy::all)]

pub mod xx_iconlet_v1 {
    use smithay_client_toolkit::reexports::client as wayland_client;
    use smithay_client_toolkit::reexports::client::protocol::*;
    use smithay_client_toolkit::reexports::protocols::xdg::shell::client::*;

    pub mod __interfaces {
        use smithay_client_toolkit::reexports::client::backend as wayland_backend;
        use smithay_client_toolkit::reexports::client::protocol::__interfaces::*;
        use smithay_client_toolkit::reexports::protocols::xdg::shell::client::__interfaces::*;
        wayland_scanner::generate_interfaces!("protocol/xx-iconlet-v1.xml");
    }
    use self::__interfaces::*;

    wayland_scanner::generate_client_code!("protocol/xx-iconlet-v1.xml");
}

pub use xx_iconlet_v1::{
    xx_icon_menu_v1, xx_icon_surface_v1, xx_iconic_toplevel_v1, xx_iconlet_manager_v1,
};
