//! UI tests: they drive the real interface through its accessibility tree with egui_kittest. The
//! raw channel endpoints replace the backend. Thus the tests send events and check the commands
//! that the UI sends. Each module has the tests of one area of the interface.

mod albums;
mod artists;
mod data;
mod fixture;
mod folders;
mod liked;
mod login;
mod menus;
mod navigation;
mod player;
mod playlists;
mod prelude;
mod queue;
mod search;
mod top_bar;
