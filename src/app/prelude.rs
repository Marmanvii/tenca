//! Shared imports for the binary's app and view modules.

pub use gpui_kit as gpui;
pub use gpui_kit::assets::IconName;
pub use gpui_kit::base::ElementExt;
pub use gpui_kit::component::button::*;
pub use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
pub use gpui_kit::component::label::Label;
pub use gpui_kit::component::list::{ListDelegate, ListItem, ListState};
pub use gpui_kit::component::menu::{
    ContextMenuExt as _, DropdownMenu as _, PopupMenu, PopupMenuItem,
};
pub use gpui_kit::component::progress::Progress;
pub use gpui_kit::component::scroll::ScrollableElement as _;
pub use gpui_kit::component::spinner::Spinner;
pub use gpui_kit::component::switch::Switch;
pub use gpui_kit::component::tab::{Tab as UiTab, TabBar};
pub use gpui_kit::component::text::TextView;
pub use gpui_kit::component::TitleBar;
pub use gpui_kit::component::*;
pub use gpui_kit::*;
pub use std::borrow::Cow;
pub use std::cell::Cell;
pub use std::collections::{HashMap, HashSet};
pub use std::path::{Path, PathBuf};
pub use std::rc::Rc;
pub use std::sync::mpsc::{Receiver, TryRecvError};
pub use std::time::{Duration, Instant};
pub use tenca::config::{
    AppearanceMode, Config, EngineMode, Language, RemoteProvider, TranscriptionMode,
    DEFAULT_SUMMARY_PRESET,
};
pub use tenca::chat as chat_core;
pub use tenca::engine::{DownloadState, Engine, EngineState, EngineStatus, ModelInfo};
pub use tenca::errors;
pub use tenca::export::{self, ExportKind};
pub use tenca::llm;
pub use tenca::meeting::{self, Meeting, Note};
pub use tenca::platform;
pub use tenca::playback::{self, Playback};
pub use tenca::preflight;
pub use tenca::session::{self, Session};
pub use tenca::stream::{self, Handle, Line};
pub use tenca::summarize;
pub use tenca::system::{self, Permission};
pub use tenca::tray;
pub use tenca::uninstall;
pub use tenca::updates;
