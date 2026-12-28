mod bidi;
mod board;
mod datatable;
mod button;
mod caption;
mod catalogue;
mod bookmark;
mod countdown;
mod cover;
mod cover_online;

/// 设置 › 外观: the 在线图库 Unsplash key, read by the settings field.
pub(crate) fn cover_online_key() -> String { cover_online::load_key() }

/// Save that key, keeping the remembered source.
pub(crate) fn set_cover_online_key(key: &str) -> std::io::Result<()> { cover_online::save_key(key) }
pub use fdl_core::editor::core;
mod drag;
pub mod emoji;
mod emoji_picker;
mod epub;
mod file;
mod find;
mod gap;
mod grid;
pub mod image;
pub mod keymap;
mod link;
pub mod links;
pub mod math;
pub mod menus;
mod overlays;
mod numbering;
mod reading;
mod scrollbar;
pub mod reminder;
mod render;
pub(crate) use render::equation_numbers;
mod subpages;
pub mod table;
pub use fdl_core::editor::table_ops;
pub mod text;
pub mod view;
