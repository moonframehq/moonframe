//! Wayland objects this mode uses beyond the window management protocol.

pub use {
    crate::session::protocol::*,
    keys::{
        river_xkb_binding_v1::{self as key, RiverXkbBindingV1 as Key},
        river_xkb_bindings_v1::RiverXkbBindingsV1 as Keys,
    },
    river_decoration_v1::RiverDecorationV1 as Decoration,
    river_node_v1::RiverNodeV1 as Node,
    river_output_v1::{self as output, RiverOutputV1 as Output},
    river_seat_v1::{self as seat, RiverSeatV1 as Seat},
    river_shell_surface_v1::RiverShellSurfaceV1 as ShellSurface,
    river_window_manager_v1::{self as manager, RiverWindowManagerV1 as Manager},
    river_window_v1::{self as window, RiverWindowV1 as Window},
    wayland_client::protocol::*,
};

mod keys {
    use crate::session::protocol::*;
    // The generated code looks for the crate here.
    #[allow(clippy::single_component_path_imports)]
    use wayland_client;
    pub mod __interfaces {
        use crate::session::protocol::__interfaces::*;
        wayland_scanner::generate_interfaces!("river-xkb-bindings-v1.xml");
    }
    use self::__interfaces::*;
    wayland_scanner::generate_client_code!("river-xkb-bindings-v1.xml");
}
