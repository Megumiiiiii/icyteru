pub mod app;
pub mod client;
pub mod composer;
pub mod connection;
pub mod context;
pub mod gateway;
pub mod markdown;
pub mod media;
pub mod ops;
pub mod platform;
pub mod rows;
pub mod select;
pub mod settings;
pub mod transcript;

pub mod ui {
    slint::include_modules!();
}
