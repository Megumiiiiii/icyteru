pub mod agents;
pub mod alerts;
#[cfg(target_os = "android")]
pub mod android;
pub mod app;
pub mod artifact;
pub mod browse;
pub mod chart;
pub mod client;
pub mod code;
pub mod comment;
pub mod composer;
pub mod connection;
pub mod context;
pub mod decode;
pub mod diary;
pub mod find;
pub mod fonts;
pub mod gateway;
pub mod groups;
pub mod hands;
pub mod identity;
pub mod inbox;
pub mod insights;
pub mod inspector;
pub mod instance;
pub mod kanban;
pub mod listing;
pub mod live;
pub mod markdown;
pub mod media;
pub mod newagent;
pub mod notice;
pub mod ops;
pub mod pet;
pub mod platform;
pub mod player;
pub mod registry;
pub mod report;
pub mod rows;
pub mod scene;
pub mod select;
pub mod sessions;
pub mod settings;
pub mod sound;
pub mod theme;
pub mod threads;
pub mod toast;
pub mod transcript;
pub mod tray;
pub mod tune;
pub mod update;
pub mod usage;
pub mod wiki;
pub mod window;

pub mod ui {
    slint::include_modules!();
}

#[cfg(not(target_os = "android"))]
pub mod tray_ui {
    include!(concat!(env!("OUT_DIR"), "/tray_ui.rs"));
}
