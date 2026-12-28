pub mod agents;
pub mod alerts;
pub mod app;
pub mod chart;
pub mod client;
pub mod code;
pub mod composer;
pub mod connection;
pub mod context;
pub mod decode;
pub mod fonts;
pub mod gateway;
pub mod inbox;
pub mod inspector;
pub mod instance;
pub mod listing;
pub mod markdown;
pub mod media;
pub mod ops;
pub mod platform;
pub mod player;
pub mod registry;
pub mod report;
pub mod rows;
pub mod scene;
pub mod select;
pub mod sessions;
pub mod settings;
pub mod theme;
pub mod toast;
pub mod transcript;
pub mod tray;
pub mod update;
pub mod wiki;
pub mod window;

pub mod ui {
    slint::include_modules!();
}
