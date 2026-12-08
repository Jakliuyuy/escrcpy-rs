use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Instant;

use escrcpy_adb::{
    AdbClient, AdbDeviceSummary, AndroidAppInfo, DeviceDetails, MdnsDeviceCandidate,
    PairingQrPayload, SyncEntry, TransferProgress,
};
use escrcpy_automation::{
    CronScheduler, ExecutionControl, UiNode, Workflow, WorkflowEvent,
};
use escrcpy_config::{
    AppPaths, CloseBehavior, ConfigScope, ConfigStore, CopilotProviderConfig, CopilotProviderKind,
    Locale, McpPermissionTier, SavedWindowBounds, ThemeMode, WinBackdropMaterial,
};
use escrcpy_mcp::{CopilotMessage, CopilotStreamEvent};
use escrcpy_platform::{
    EdgeAutoHideController, EmbeddedHandle, GlobalHotkeyManager, InputHookHandle,
    NativePlatformHost, TrayManager, WatchHandle, WindowBounds, WindowEvent,
};
use escrcpy_scrcpy::{
    ControlChannelHandle, GnirehtetManager, GroupController, KeymapProfile, KeymapRuntime,
    ScrcpyProcess,
};
use iced::widget::qr_code;
use iced::window;
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::layout_math::TerminalBuffer;
use crate::theme::{ApplePalette, ResolvedAppearance};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WindowRole {
    Main,
    FloatingBar(String),
    KeymapOverlay(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum NavTab {
    #[default]
    Devices,
    Preferences,
    Files,
    Terminal,
    Automation,
    Copilot,
    About,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DeviceSubView {
    #[default]
    Overview,
    GridLayout,
    AppManager(String),
    GroupControl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PrefsCategory {
    #[default]
    Common,
    Video,
    Audio,
    Window,
    Device,
    Input,
    Record,
    Camera,
    Launch,
    RawJson,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum PrefsScope {
    #[default]
    Global,
    Device(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StepDraftKind {
    #[default]
    Tap,
    Swipe,
    Wait,
    Shell,
    TextInput,
    Keycode,
    LaunchApp,
    Screenshot,
}

#[derive(Debug, Clone)]
pub enum TerminalCmd {
    Write(Vec<u8>),
    Resize(u16, u16),
    Close,
}

#[derive(Debug, Clone)]
pub enum TerminalEvent {
    Connected(String, mpsc::UnboundedSender<TerminalCmd>, bool),
    Chunk(Vec<u8>),
    Exited(Option<i32>),
    Error(String),
}

pub struct ActiveMirror {
    pub serial: String,
    pub pid: u32,
    pub process: Arc<tokio::sync::Mutex<ScrcpyProcess>>,
    pub control: Option<ControlChannelHandle>,
    pub watch_handle: Option<WatchHandle>,
    pub embedded_handle: Option<EmbeddedHandle>,
    pub is_embedded: bool,
    pub last_bounds: Option<WindowBounds>,
    pub dpi: u32,
    pub scrcpy_logs: Vec<String>,
}

pub struct FloatingBarState {
    pub window_id: window::Id,
    pub serial: String,
    pub hwnd: Option<isize>,
    pub page: usize,
    pub auto_hide: EdgeAutoHideController,
    pub pinned: bool,
    pub reorder_selected: Option<usize>,
    pub docked_bounds: WindowBounds,
    pub last_applied_bounds: Option<WindowBounds>,
    pub pointer_inside: bool,
}

pub struct KeymapOverlayState {
    pub window_id: window::Id,
    pub serial: String,
    pub hwnd: Option<isize>,
    pub edit_mode: bool,
    pub profile: KeymapProfile,
    pub selected_node: Option<usize>,
    pub dragging_node: Option<usize>,
    pub runtime: Option<Arc<tokio::sync::Mutex<KeymapRuntime>>>,
    pub input_hook: Option<InputHookHandle>,
    pub profile_path_input: String,
    pub keybind_vk_input: String,
    pub node_label_input: String,
}

#[derive(Debug, Clone)]
pub struct TransferState {
    pub label: String,
    pub progress: Option<TransferProgress>,
    pub cancel: CancellationToken,
}

#[derive(Debug, Clone)]
pub struct CopilotUiItem {
    pub role: String,
    pub title: String,
    pub body: String,
    pub is_error: bool,
}

#[derive(Clone)]
pub struct PendingToolConfirm {
    pub tool_name: String,
    pub args_pretty: String,
    pub responder: Arc<Mutex<Option<oneshot::Sender<bool>>>>,
}

impl std::fmt::Debug for PendingToolConfirm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingToolConfirm")
            .field("tool_name", &self.tool_name)
            .field("args_pretty", &self.args_pretty)
            .finish()
    }
}

#[derive(Debug, Clone)]
pub struct ToastNotice {
    pub text: String,
    pub is_error: bool,
    pub created_at: Instant,
}

#[derive(Debug, Clone)]
pub enum Message {
    // Lifecycle & Windowing
    WindowOpened(window::Id),
    WindowClosed(window::Id),
    WindowCloseRequested(window::Id),
    WindowRawId(window::Id, u64),
    SystemThemeChanged(iced::theme::Mode),
    Tick(Instant),
    KeyPressed(window::Id, iced::keyboard::Key, iced::keyboard::Modifiers),
    KeyReleased(window::Id, iced::keyboard::Key, iced::keyboard::Modifiers),
    ResolveCloseBehavior(CloseBehavior),
    DismissClosePrompt,
    QuitApp,

    // Navigation & Global Chrome
    SelectTab(NavTab),
    ToggleLocale,
    CycleTheme,
    ToggleReduceMotion(bool),
    ToggleReduceTransparency(bool),
    ToggleIncreaseContrast(bool),
    SetWin11Material(WinBackdropMaterial),
    SelectActiveDevice(String),
    ClearToast,

    // Devices & Wireless
    AdbDevicesSnapshot(Vec<AdbDeviceSummary>),
    AdbStreamError(String),
    RefreshDevices,
    DeviceDetailsLoaded(String, Result<DeviceDetails, String>),
    ToggleSelectDevice(String, bool),
    SelectAllDevices(bool),
    WifiAddrChanged(String),
    ConnectWifi,
    WifiConnectFinished(Result<String, String>),
    AutoConnectFinished(Vec<String>),
    DisconnectWifi(String),
    EnableTcpip(String),
    TcpipFinished(String, Result<(), String>),
    PairAddrChanged(String),
    PairCodeChanged(String),
    PairWireless,
    PairFinished(Result<String, String>),
    GeneratePairingQr,
    ScanMdns,
    MdnsScanFinished(Result<Vec<MdnsDeviceCandidate>, String>),
    ConnectMdnsCandidate(String),
    RemarkDraftChanged(String, String),
    SaveRemark(String),
    SetDeviceSubView(DeviceSubView),

    // Mirroring & Floating Bar & Embedded
    StartMirror { serial: String, embedded: bool },
    MirrorStarted(Result<MirrorLaunchOk, String>),
    StopMirror(String),
    ToggleEmbedMirror(String),
    ToggleFloatingBar(String),
    FloatingAction(String, String),
    FloatingPage(String, isize),
    FloatingTogglePin(String),
    FloatingReorderClick(String, usize),
    FloatingPointerEntered(String),
    FloatingPointerLeft(String),
    ControlChannelConnected(String, Result<ControlChannelHandle, String>),
    ScreenshotDevice(String),
    ScreenshotFinished(String, Result<PathBuf, String>),
    PlatformWindowEvents(Vec<WindowEvent>),

    // Batch & Grid Layout
    SetGridCols(u32),
    SetGridRows(u32),
    AutoArrangeGrid,
    MoveGridItem(String, i32, i32),
    ResizeGridItem(String, u32, u32),
    ApplyGridToScrcpyConfig,
    GridPresetNameChanged(String),
    SaveGridPreset,
    LoadGridPreset(String),
    BatchApkPathChanged(String),
    BatchPushLocalChanged(String),
    BatchPushRemoteChanged(String),
    RunBatchMirror,
    RunBatchScreenshot,
    RunBatchInstallApk,
    RunBatchPushFile,
    BatchOpFinished(String),

    // Group Control
    SetGroupMaster(Option<String>),
    ToggleGroupFollower(String, bool),
    GroupBroadcastKey(i32),
    GroupClipboardDraftChanged(String),
    GroupBroadcastClipboard,
    GroupTextDraftChanged(String),
    GroupBroadcastText,
    GroupTouchTest(i32, i32),

    // App Manager & Shortcuts
    OpenAppManager(String),
    AppsIncludeSystemChanged(bool),
    AppsSearchChanged(String),
    RefreshApps(String),
    AppsLoaded(String, Result<Vec<AndroidAppInfo>, String>),
    ToggleSelectApp(String),
    SelectAllApps(bool),
    BatchUninstallApps(String),
    BatchForceStopApps(String),
    BatchExtractApks(String),
    ApkInstallPathChanged(String),
    InstallApk(String),
    ApkOpFinished(String),
    UninstallApp(String, String),
    ForceStopApp(String, String),
    ApkExtractDirChanged(String),
    ExtractApk(String, String),
    VdSizeChanged(String),
    LaunchAppVirtualDisplay(String, String),
    ShortcutNameChanged(String),
    CreateAppShortcut(String, String),

    // Keymap Overlay
    ToggleKeymapOverlay(String),
    KeymapToggleEditMode(String),
    KeymapAddNode(String, KeymapNodeKind),
    KeymapSelectNode(String, Option<usize>),
    KeymapMoveNode(String, usize, f32, f32),
    KeymapDeleteSelected(String),
    KeymapProfilePathChanged(String, String),
    KeymapKeybindInputChanged(String, String),
    KeymapNodeLabelInputChanged(String, String),
    KeymapApplyNodeEdit(String),
    KeymapSaveProfile(String),
    KeymapLoadProfile(String),
    KeymapProfileLoaded(String, Result<KeymapProfile, String>),

    // Preferences (9 Categories)
    SelectPrefsCategory(PrefsCategory),
    SetPrefsScope(PrefsScope),
    UpdateCommonSetting(CommonPatch),
    UpdateScrcpyPref(ScrcpyPatch),
    RawJsonChanged(String),
    ApplyRawJson,
    ImportExportPathChanged(String),
    ExportConfigJson,
    ImportConfigJson,
    ResetConfigScope(ConfigScope),
    RestartAdbServer,
    AdbRestartFinished(Result<(), String>),

    // File Manager (`sync:`)
    FilesPathChanged(String),
    FilesSearchChanged(String),
    FilesNavigate(String),
    FilesNavigateUp,
    FilesRefresh,
    FilesListed(String, Result<Vec<SyncEntry>, String>),
    FilesLocalUploadChanged(String),
    FilesLocalDownloadDirChanged(String),
    FilesUpload,
    FilesDownload(String),
    FilesTransferProgress(TransferProgress),
    FilesCancelTransfer,
    FilesTransferFinished(Result<String, String>),
    FilesMkdirNameChanged(String),
    FilesMkdir,
    FilesRenameFromChanged(String),
    FilesRenameToChanged(String),
    FilesRenameOrMove,
    FilesDelete(String, bool),
    FilesOpFinished(Result<String, String>),

    // Terminal
    TerminalConnect(String),
    TerminalDisconnect,
    TerminalStreamEvent(TerminalEvent),
    TerminalInputChanged(String),
    TerminalSendLine,
    TerminalHistoryUp,
    TerminalHistoryDown,
    TerminalSnippet(String),
    TerminalClear,
    TerminalCopyAll,

    // Gnirehtet
    GnirehtetStart(String),
    GnirehtetStop(String),
    GnirehtetFinished(String, Result<(), String>),
    GnirehtetToggleFix(bool),
    GnirehtetClearLogs,

    // Automation & Cron
    SelectWorkflow(usize),
    NewWorkflow,
    DeleteWorkflow(usize),
    WorkflowNameChanged(String),
    StepDraftKindChanged(StepDraftKind),
    StepDraftXChanged(String),
    StepDraftYChanged(String),
    StepDraftX2Changed(String),
    StepDraftY2Changed(String),
    StepDraftArgChanged(String),
    StepDraftWaitChanged(String),
    AddWorkflowStep,
    RemoveWorkflowStep(usize),
    BatchCsvChanged(String),
    CronExprChanged(String),
    RegisterCronJob,
    UnregisterCronJob(String),
    DumpUiHierarchy,
    UiHierarchyLoaded(Result<Vec<UiNode>, String>),
    PickUiNode(UiNode),
    TemplateB64Changed(String),
    TemplateThresholdChanged(String),
    TemplateRoiChanged(String),
    TestTemplateMatch,
    TemplateMatchFinished(Result<String, String>),
    RunAutomationWorkflow,
    TogglePauseAutomation,
    AbortAutomation,
    AutomationEvents(Vec<WorkflowEvent>),
    AutomationFinished,
    WorkflowJsonPathChanged(String),
    ExportWorkflowJson,
    ImportWorkflowJson,

    // Copilot & MCP
    CopilotInputChanged(String),
    CopilotSend,
    CopilotStop,
    CopilotStreamBatch(Vec<CopilotStreamEvent>),
    CopilotTurnDone(Result<Vec<CopilotMessage>, String>),
    CopilotConfirmPrompt(PendingToolConfirm),
    CopilotRespondConfirm(bool),
    CopilotClearChat,
    SetMcpPermissionTier(McpPermissionTier),
    ToggleMcpHttpServer(bool),
    SetMcpHttpPort(String),
    SelectCopilotProvider(String),
    CopilotNewProviderNameChanged(String),
    CopilotNewProviderKindChanged(CopilotProviderKind),
    CopilotNewProviderUrlChanged(String),
    CopilotNewProviderKeyChanged(String),
    CopilotNewProviderModelChanged(String),
    SaveCopilotProvider,
    DeleteCopilotProvider(String),
}

#[derive(Clone)]
pub struct MirrorLaunchOk {
    pub serial: String,
    pub pid: u32,
    pub process: Arc<tokio::sync::Mutex<ScrcpyProcess>>,
    pub embedded: bool,
}

impl std::fmt::Debug for MirrorLaunchOk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MirrorLaunchOk")
            .field("serial", &self.serial)
            .field("pid", &self.pid)
            .field("embedded", &self.embedded)
            .finish()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeymapNodeKind {
    Tap,
    JoystickWasd,
    Swipe,
    CameraLook,
    Macro,
}

#[derive(Debug, Clone)]
pub enum CommonPatch {
    AdbHost(String),
    AdbPort(u16),
    AdbDir(String),
    ScrcpyDir(String),
    GnirehtetDir(String),
    SaveDir(String),
    ConcurrencyLimit(usize),
    ScrcpyAppend(String),
    GnirehtetAppend(String),
    EnvVars(String),
    AutoConnect(bool),
    AutoMirror(bool),
    FloatControl(bool),
    EdgeHidden(bool),
    EmbeddedMirror(bool),
    CloseBehavior(CloseBehavior),
    ThemeMode(ThemeMode),
    Locale(Locale),
    Debug(bool),
}

#[derive(Debug, Clone)]
pub enum ScrcpyPatch {
    // 1. Video
    NoVideo(Option<bool>),
    VideoSource(Option<String>),
    MaxSize(Option<u32>),
    VideoBitRate(Option<String>),
    MaxFps(Option<f32>),
    VideoCodec(Option<String>),
    Hwdec(Option<String>),
    DisplayOrientation(Option<String>),
    Crop(Option<String>),
    DisplayId(Option<u32>),
    RenderFit(Option<String>),
    NoMipmaps(Option<bool>),
    // 2. Audio
    NoAudio(Option<bool>),
    AudioDup(Option<bool>),
    AudioSource(Option<String>),
    AudioCodec(Option<String>),
    AudioBitRate(Option<String>),
    RequireAudio(Option<bool>),
    // 3. Window
    WindowTitle(Option<String>),
    WindowX(Option<i32>),
    WindowY(Option<i32>),
    WindowWidth(Option<u32>),
    WindowHeight(Option<u32>),
    WindowBorderless(Option<bool>),
    Fullscreen(Option<bool>),
    AlwaysOnTop(Option<bool>),
    DisableScreensaver(Option<bool>),
    NoWindow(Option<bool>),
    // 4. Device
    StayAwake(Option<bool>),
    TurnScreenOff(Option<bool>),
    PowerOffOnClose(Option<bool>),
    NoPowerOn(Option<bool>),
    ShowTouches(Option<bool>),
    NoCleanup(Option<bool>),
    NoClipboardAutosync(Option<bool>),
    PushTarget(Option<String>),
    // 5. Input
    NoControl(Option<bool>),
    Keyboard(Option<String>),
    Mouse(Option<String>),
    PreferText(Option<bool>),
    RawKeyEvents(Option<bool>),
    LegacyPaste(Option<bool>),
    Gamepad(Option<String>),
    Otg(Option<bool>),
    // 6. Record
    RecordPath(Option<String>),
    RecordFormat(Option<String>),
    TimeLimit(Option<u32>),
    NoVideoPlayback(Option<bool>),
    NoAudioPlayback(Option<bool>),
    // 7. Camera
    CameraId(Option<String>),
    CameraFacing(Option<String>),
    CameraSize(Option<String>),
    CameraFps(Option<u32>),
    CameraTorch(Option<bool>),
    // 8. Launch & Virtual Display
    NewDisplay(Option<String>),
    StartApp(Option<String>),
    DisplayImePolicy(Option<String>),
    FlexDisplay(Option<bool>),
    NoVdDestroyContent(Option<bool>),
    NoVdSystemDecorations(Option<bool>),
}

pub struct AppState {
    pub store: ConfigStore,
    pub adb: Arc<AdbClient>,
    pub platform: NativePlatformHost,
    pub system_dark: bool,
    pub started_at: Instant,
    pub anim_time_sec: f32,

    // Windows
    pub windows: HashMap<window::Id, WindowRole>,
    pub main_window_id: Option<window::Id>,
    pub main_window_hwnd: Option<isize>,
    pub floating_bars: HashMap<String, FloatingBarState>,
    pub keymap_overlays: HashMap<String, KeymapOverlayState>,
    pub close_prompt_open: bool,

    // Navigation & Toast
    pub active_tab: NavTab,
    pub toast: Option<ToastNotice>,

    // Devices & Wireless & Batch & Grid & Group
    pub devices: Vec<AdbDeviceSummary>,
    pub device_details: HashMap<String, DeviceDetails>,
    pub selected_devices: HashSet<String>,
    pub active_device_serial: Option<String>,
    pub adb_stream_status: String,
    pub wifi_addr_input: String,
    pub pair_addr_input: String,
    pub pair_code_input: String,
    pub pairing_qr: Option<(PairingQrPayload, qr_code::Data)>,
    pub mdns_candidates: Vec<MdnsDeviceCandidate>,
    pub mdns_scanning: bool,
    pub remark_drafts: HashMap<String, String>,
    pub device_subview: DeviceSubView,

    pub grid_cols: u32,
    pub grid_rows: u32,
    pub grid_bounds: HashMap<String, SavedWindowBounds>,
    pub grid_preset_name: String,

    pub batch_apk_path: String,
    pub batch_push_local: String,
    pub batch_push_remote: String,

    pub active_mirrors: HashMap<String, ActiveMirror>,
    pub auto_mirrored_serials: HashSet<String>,
    pub mirror_event_rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<WindowEvent>>>>,
    pub mirror_event_tx: mpsc::UnboundedSender<WindowEvent>,

    pub group_master: Option<String>,
    pub group_followers: HashSet<String>,
    pub group_controller: Arc<tokio::sync::Mutex<GroupController>>,
    pub group_clipboard_draft: String,
    pub group_text_draft: String,

    // App Manager
    pub apps_list: Vec<AndroidAppInfo>,
    pub apps_include_system: bool,
    pub apps_search: String,
    pub apps_loading: bool,
    pub apps_selected: HashSet<String>,
    pub apk_install_path: String,
    pub apk_extract_dir: String,
    pub vd_size_input: String,
    pub shortcut_name_input: String,

    // Preferences
    pub prefs_scope: PrefsScope,
    pub prefs_category: PrefsCategory,
    pub raw_json_draft: String,
    pub import_export_path: String,
    pub adb_restart_busy: bool,

    // File Manager (`sync:`)
    pub files_path: String,
    pub files_search: String,
    pub files_entries: Vec<SyncEntry>,
    pub files_loading: bool,
    pub files_local_upload: String,
    pub files_local_download_dir: String,
    pub files_mkdir_name: String,
    pub files_rename_from: String,
    pub files_rename_to: String,
    pub files_transfer: Option<TransferState>,

    // Terminal
    pub terminal_serial: Option<String>,
    pub terminal_buffer: TerminalBuffer,
    pub terminal_input: String,
    pub terminal_history: Vec<String>,
    pub terminal_history_idx: Option<usize>,
    pub terminal_tx: Option<mpsc::UnboundedSender<TerminalCmd>>,
    pub terminal_connected: bool,
    pub terminal_pending_bytes: Vec<u8>,
    pub terminal_event_tx: mpsc::UnboundedSender<TerminalEvent>,
    pub terminal_event_rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<TerminalEvent>>>>,

    // Gnirehtet
    pub gnirehtet_manager: Arc<tokio::sync::Mutex<Option<GnirehtetManager>>>,
    pub gnirehtet_active: HashSet<String>,
    pub gnirehtet_logs: Vec<String>,
    pub gnirehtet_log_rx: Option<tokio::sync::broadcast::Receiver<String>>,

    // Automation & Cron
    pub workflows: Vec<Workflow>,
    pub active_workflow_idx: usize,
    pub step_draft_kind: StepDraftKind,
    pub step_draft_x: String,
    pub step_draft_y: String,
    pub step_draft_x2: String,
    pub step_draft_y2: String,
    pub step_draft_arg: String,
    pub step_draft_wait_ms: String,
    pub batch_csv_text: String,
    pub cron_expr_input: String,
    pub cron_scheduler: CronScheduler,
    pub ui_nodes: Vec<UiNode>,
    pub ui_dump_loading: bool,
    pub template_b64_input: String,
    pub template_threshold_input: String,
    pub template_roi_input: String,
    pub template_match_result: Option<String>,
    pub automation_logs: Vec<String>,
    pub automation_control: Option<ExecutionControl>,
    pub automation_running: bool,
    pub automation_event_tx: mpsc::UnboundedSender<WorkflowEvent>,
    pub automation_event_rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<WorkflowEvent>>>>,
    pub workflow_json_path: String,

    // Copilot & MCP
    pub copilot_messages: Vec<CopilotUiItem>,
    pub copilot_history: Vec<CopilotMessage>,
    pub copilot_input: String,
    pub copilot_streaming: bool,
    pub copilot_stream_buf: String,
    pub copilot_cancel: Option<CancellationToken>,
    pub copilot_stream_tx: mpsc::UnboundedSender<CopilotStreamEvent>,
    pub copilot_stream_rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<CopilotStreamEvent>>>>,
    pub copilot_confirm_rx: Arc<Mutex<Option<mpsc::UnboundedReceiver<PendingToolConfirm>>>>,
    pub copilot_confirm_tx: mpsc::UnboundedSender<PendingToolConfirm>,
    pub copilot_pending_confirm: Option<PendingToolConfirm>,
    pub copilot_new_name: String,
    pub copilot_new_kind: CopilotProviderKind,
    pub copilot_new_url: String,
    pub copilot_new_key: String,
    pub copilot_new_model: String,
    pub mcp_http_cancel: Option<CancellationToken>,
    pub mcp_http_running: bool,
    pub mcp_http_port_draft: String,

    // Tray & Global Hotkeys
    pub tray: Option<TrayManager>,
    pub hotkeys: Option<GlobalHotkeyManager>,
}

impl AppState {
    pub fn new(store: ConfigStore, system_dark: bool) -> Self {
        let adb = Arc::new(AdbClient::from_config(&store.config.common, &store.paths));
        let raw_json_draft = store.to_pretty_json().unwrap_or_default();
        let mcp_http_port_draft = store.config.common.mcp_http_port.to_string();
        let import_export_path = store
            .paths
            .data_dir
            .join("escrcpy-config-export.json")
            .to_string_lossy()
            .into_owned();
        let workflow_json_path = store
            .paths
            .workflows_dir
            .join("workflow.json")
            .to_string_lossy()
            .into_owned();

        let (mirror_event_tx, mirror_event_rx) = mpsc::unbounded_channel();
        let (terminal_event_tx, terminal_event_rx) = mpsc::unbounded_channel();
        let (automation_event_tx, automation_event_rx) = mpsc::unbounded_channel();
        let (copilot_stream_tx, copilot_stream_rx) = mpsc::unbounded_channel();
        let (copilot_confirm_tx, copilot_confirm_rx) = mpsc::unbounded_channel();

        let gnirehtet_mgr = Self::build_gnirehtet_manager(&store.paths, &store.config.common);
        let gnirehtet_log_rx = gnirehtet_mgr.as_ref().map(|m| m.subscribe_logs());
        let default_wf = Workflow {
            id: "wf-demo".to_string(),
            name: "Quick Health Check".to_string(),
            description: "Captures screenshot and waits briefly".to_string(),
            steps: vec![
                escrcpy_automation::WorkflowStep::Wait { ms: 300 },
                escrcpy_automation::WorkflowStep::Screenshot { save_dir: None },
            ],
            variables: HashMap::new(),
            cron: None,
        };

        let tray = TrayManager::new(Default::default());
        tray.set_tooltip("escrcpy-rs");
        let hotkeys = GlobalHotkeyManager::new().ok();

        Self {
            store,
            adb,
            platform: NativePlatformHost::new(),
            system_dark,
            started_at: Instant::now(),
            anim_time_sec: 0.0,
            windows: HashMap::new(),
            main_window_id: None,
            main_window_hwnd: None,
            floating_bars: HashMap::new(),
            keymap_overlays: HashMap::new(),
            close_prompt_open: false,
            active_tab: NavTab::Devices,
            toast: None,
            devices: Vec::new(),
            device_details: HashMap::new(),
            selected_devices: HashSet::new(),
            active_device_serial: None,
            adb_stream_status: "Connecting to ADB...".to_string(),
            wifi_addr_input: String::new(),
            pair_addr_input: String::new(),
            pair_code_input: String::new(),
            pairing_qr: None,
            mdns_candidates: Vec::new(),
            mdns_scanning: false,
            remark_drafts: HashMap::new(),
            device_subview: DeviceSubView::Overview,
            grid_cols: 2,
            grid_rows: 2,
            grid_bounds: HashMap::new(),
            grid_preset_name: "Default 2x2".to_string(),
            batch_apk_path: String::new(),
            batch_push_local: String::new(),
            batch_push_remote: "/sdcard/Download/".to_string(),
            active_mirrors: HashMap::new(),
            auto_mirrored_serials: HashSet::new(),
            mirror_event_rx: Arc::new(Mutex::new(Some(mirror_event_rx))),
            mirror_event_tx,
            group_master: None,
            group_followers: HashSet::new(),
            group_controller: Arc::new(tokio::sync::Mutex::new(GroupController::default())),
            group_clipboard_draft: String::new(),
            group_text_draft: String::new(),
            apps_list: Vec::new(),
            apps_include_system: false,
            apps_search: String::new(),
            apps_loading: false,
            apps_selected: HashSet::new(),
            apk_install_path: String::new(),
            apk_extract_dir: std::env::temp_dir().to_string_lossy().into_owned(),
            vd_size_input: "1080x1920/320".to_string(),
            shortcut_name_input: String::new(),
            prefs_scope: PrefsScope::Global,
            prefs_category: PrefsCategory::Common,
            raw_json_draft,
            import_export_path,
            adb_restart_busy: false,
            files_path: "/sdcard".to_string(),
            files_search: String::new(),
            files_entries: Vec::new(),
            files_loading: false,
            files_local_upload: String::new(),
            files_local_download_dir: std::env::temp_dir().to_string_lossy().into_owned(),
            files_mkdir_name: String::new(),
            files_rename_from: String::new(),
            files_rename_to: String::new(),
            files_transfer: None,
            terminal_serial: None,
            terminal_buffer: TerminalBuffer::new(),
            terminal_input: String::new(),
            terminal_history: Vec::new(),
            terminal_history_idx: None,
            terminal_tx: None,
            terminal_connected: false,
            terminal_pending_bytes: Vec::new(),
            terminal_event_tx,
            terminal_event_rx: Arc::new(Mutex::new(Some(terminal_event_rx))),
            gnirehtet_manager: Arc::new(tokio::sync::Mutex::new(gnirehtet_mgr)),
            gnirehtet_active: HashSet::new(),
            gnirehtet_logs: Vec::new(),
            gnirehtet_log_rx,
            workflows: vec![default_wf],
            active_workflow_idx: 0,
            step_draft_kind: StepDraftKind::Tap,
            step_draft_x: "500".to_string(),
            step_draft_y: "500".to_string(),
            step_draft_x2: "500".to_string(),
            step_draft_y2: "200".to_string(),
            step_draft_arg: String::new(),
            step_draft_wait_ms: "500".to_string(),
            batch_csv_text: "device_serial,account\n".to_string(),
            cron_expr_input: "*/5 * * * *".to_string(),
            cron_scheduler: CronScheduler::new(),
            ui_nodes: Vec::new(),
            ui_dump_loading: false,
            template_b64_input: String::new(),
            template_threshold_input: "0.85".to_string(),
            template_roi_input: String::new(),
            template_match_result: None,
            automation_logs: Vec::new(),
            automation_control: None,
            automation_running: false,
            automation_event_tx,
            automation_event_rx: Arc::new(Mutex::new(Some(automation_event_rx))),
            workflow_json_path,
            copilot_messages: Vec::new(),
            copilot_history: vec![CopilotMessage::system(
                "You are escrcpy-rs Copilot. Use the provided Android device tools carefully and summarize actions concisely.",
            )],
            copilot_input: String::new(),
            copilot_streaming: false,
            copilot_stream_buf: String::new(),
            copilot_cancel: None,
            copilot_stream_tx,
            copilot_stream_rx: Arc::new(Mutex::new(Some(copilot_stream_rx))),
            copilot_confirm_rx: Arc::new(Mutex::new(Some(copilot_confirm_rx))),
            copilot_confirm_tx,
            copilot_pending_confirm: None,
            copilot_new_name: "OpenAI".to_string(),
            copilot_new_kind: CopilotProviderKind::OpenAi,
            copilot_new_url: "https://api.openai.com/v1".to_string(),
            copilot_new_key: String::new(),
            copilot_new_model: "gpt-4o-mini".to_string(),
            mcp_http_cancel: None,
            mcp_http_running: false,
            mcp_http_port_draft,
            tray: Some(tray),
            hotkeys,
        }
    }

    pub fn build_gnirehtet_manager(
        paths: &AppPaths,
        common: &escrcpy_config::CommonSettings,
    ) -> Option<GnirehtetManager> {
        let bin = paths.resolve_gnirehtet_bin(common.gnirehtet_dir.as_deref())?;
        let apk = paths.resolve_gnirehtet_apk(common.gnirehtet_dir.as_deref())?;
        Some(GnirehtetManager::new(bin, apk))
    }

    pub fn appearance(&self) -> ResolvedAppearance {
        ResolvedAppearance::resolve(
            self.store.config.common.theme,
            self.system_dark,
            &self.store.config.common.accessibility,
        )
    }

    pub fn palette(&self) -> ApplePalette {
        ApplePalette::from_appearance(self.appearance())
    }

    pub fn locale(&self) -> Locale {
        self.store.config.common.language
    }

    pub fn t(&self, key: &str) -> &'static str {
        escrcpy_config::i18n::t(self.locale(), key)
    }

    pub fn set_toast(&mut self, text: impl Into<String>, is_error: bool) {
        self.toast = Some(ToastNotice {
            text: text.into(),
            is_error,
            created_at: Instant::now(),
        });
    }

    pub fn active_or_first_online_serial(&self) -> Option<String> {
        if let Some(sel) = &self.active_device_serial
            && self
                .devices
                .iter()
                .any(|d| &d.serial == sel && d.state == escrcpy_adb::DeviceState::Device)
        {
            return Some(sel.clone());
        }
        self.devices
            .iter()
            .find(|d| d.state == escrcpy_adb::DeviceState::Device)
            .map(|d| d.serial.clone())
            .or_else(|| self.active_device_serial.clone())
            .or_else(|| self.devices.first().map(|d| d.serial.clone()))
    }

    pub fn rebuild_adb_client(&mut self) {
        self.adb = Arc::new(AdbClient::from_config(
            &self.store.config.common,
            &self.store.paths,
        ));
    }

    pub fn active_copilot_provider(&self) -> Option<CopilotProviderConfig> {
        let active_id = self.store.config.common.active_copilot_provider.as_deref();
        if let Some(id) = active_id
            && let Some(found) = self
                .store
                .config
                .common
                .copilot_providers
                .iter()
                .find(|p| p.id == id)
        {
            return Some(found.clone());
        }
        self.store
            .config
            .common
            .copilot_providers
            .first()
            .cloned()
    }
}
