//! Platform-independent island logic. Nothing here touches Windows, so every
//! behaviour can be unit tested with a fake clock.

pub mod activity;
pub mod agents;
pub mod airpods;
pub mod artwork_color;
pub mod backup;
pub mod clock_timer;
pub mod config;
pub mod config_state;
pub mod convert;
pub mod copies;
pub mod coverage;
pub mod direct;
pub mod drop;
pub mod ear;
pub mod edge;
pub mod files;
pub mod firewall;
pub mod focus;
pub mod fullscreen;
pub mod geometry;
pub mod http;
pub mod i18n;
pub mod ics;
pub mod indicator;
pub mod layout;
pub mod media;
pub mod media_kind;
pub mod migration;
pub mod notifications;
pub mod presentation;
pub mod qr;
pub mod quick_controls;
pub mod receive;
pub mod schedule;
pub mod scheduler;
pub mod settings;
pub mod settings_search;
pub mod shelf;
pub mod timer;
pub mod transfer;
pub mod update;
pub mod zip;

pub use activity::{Activity, Bubble, Icon, Kind, Millis, TimerView};
pub use fullscreen::FullscreenWatch;
pub use indicator::{Indicator, LoadTracker, NetworkState, NetworkTracker, SystemTracker};
pub use layout::{
    IslandStyle, Material, MediaButton, Pill, ProgressStyle, StartMode, TaskLayout, TimerButton,
};
pub use media::MediaSnapshot;
pub use schedule::Upcoming;
pub use scheduler::{
    CalendarState, ConvertView, FocusView, Frame, HomeView, Island, PanelView, Presentation,
    Suppression,
};
pub use timer::Timer;
