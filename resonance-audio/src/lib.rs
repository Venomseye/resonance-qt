//! Audio engine shared by the GTK and Qt frontends. It only needs a GLib main
//! loop on the thread that creates the `Player` (GTK and Qt both provide one).
pub mod alac;
pub mod player;
