pub mod app;
pub mod client;
pub mod gateway;
pub mod markdown;
pub mod rows;
pub mod settings;
pub mod transcript;

pub mod ui {
    slint::include_modules!();
}
