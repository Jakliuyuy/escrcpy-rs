//! Scrcpy v5.0.1 CLI builder, control-only TCP channel, keymaps, group control & Gnirehtet (Milestone M2b).

pub mod command;
pub mod control;
pub mod gnirehtet;
pub mod group;
pub mod keymap;
pub mod process;
pub mod protocol;

pub use command::{ScrcpyCommandBuilder, parse_extra_args};
pub use control::{
    ControlChannel, ControlChannelHandle, REMOTE_SCRCPY_SERVER_PATH, SCRCPY_SERVER_VERSION,
    build_control_server_cmd,
};
pub use gnirehtet::{GNIREHTET_PACKAGE, GnirehtetManager};
pub use group::{
    FollowerDevice, GroupController, effective_dimensions, normalize_and_clamp_coords,
};
pub use keymap::{
    DEFAULT_POINTER_BASE_ID, KeymapNode, KeymapProfile, KeymapRuntime, MacroOp, POINTER_SLOT_COUNT,
    PointerAllocator, TouchSlotKey, WasdStickState,
};
pub use process::{ScrcpyProcess, build_scrcpy_env};
pub use protocol::{
    AKEY_EVENT_ACTION_DOWN, AKEY_EVENT_ACTION_UP, AMOTION_EVENT_ACTION_CANCEL,
    AMOTION_EVENT_ACTION_DOWN, AMOTION_EVENT_ACTION_HOVER_MOVE, AMOTION_EVENT_ACTION_MOVE,
    AMOTION_EVENT_ACTION_POINTER_DOWN, AMOTION_EVENT_ACTION_POINTER_UP, AMOTION_EVENT_ACTION_UP,
    COPY_KEY_COPY, COPY_KEY_CUT, COPY_KEY_NONE, ControlMessage, DeviceMessage,
    INJECT_TEXT_MAX_LENGTH, SET_CLIPBOARD_MAX_LENGTH, float_to_i16_fixed, float_to_u16_fixed,
    split_utf8_chunks,
};

pub fn crate_name() -> &'static str {
    "escrcpy-scrcpy"
}

pub type Result<T> = std::result::Result<T, ScrcpyError>;

#[derive(Debug, thiserror::Error)]
pub enum ScrcpyError {
    #[error("ADB error: {0}")]
    Adb(#[from] escrcpy_adb::AdbError),
    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
    #[error("Control handshake failed: {0}")]
    Handshake(String),
    #[error("Process error: {0}")]
    Process(String),
    #[error("Protocol error: {0}")]
    Protocol(String),
}
