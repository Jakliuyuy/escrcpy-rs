use crate::Locale;

macro_rules! define_i18n {
    ( $( $key:literal => ( $en:literal, $zh:literal ) ),* $(,)? ) => {
        pub fn t(locale: Locale, key: &str) -> &'static str {
            match (locale, key) {
                $(
                    (Locale::EnUs, $key) => $en,
                    (Locale::ZhCn, $key) => $zh,
                )*
                _ => "",
            }
        }

        pub fn all_keys() -> &'static [&'static str] {
            &[ $( $key ),* ]
        }
    };
}

define_i18n! {
    // App & Navigation
    "app.title" => ("escrcpy-rs", "escrcpy-rs"),
    "app.subtitle" => ("Android Device Workstation", "Android 设备控制工作台"),
    "nav.devices" => ("Devices", "设备管理"),
    "nav.preferences" => ("Preferences", "偏好设置"),
    "nav.files" => ("Files", "文件管理"),
    "nav.terminal" => ("Terminal", "终端"),
    "nav.automation" => ("Automation", "自动化"),
    "nav.copilot" => ("Copilot & MCP", "Copilot 与 MCP"),
    "nav.about" => ("About", "关于"),

    // Common Actions & Status
    "common.save" => ("Save", "保存"),
    "common.cancel" => ("Cancel", "取消"),
    "common.confirm" => ("Confirm", "确认"),
    "common.reset" => ("Reset", "重置"),
    "common.reset_all" => ("Reset All", "全部重置"),
    "common.import" => ("Import JSON", "导入配置"),
    "common.export" => ("Export JSON", "导出配置"),
    "common.raw_json" => ("Raw JSON", "原始 JSON"),
    "common.apply" => ("Apply", "应用"),
    "common.refresh" => ("Refresh", "刷新"),
    "common.delete" => ("Delete", "删除"),
    "common.rename" => ("Rename", "重命名"),
    "common.search" => ("Search", "搜索"),
    "common.close" => ("Close", "关闭"),
    "common.inherit" => ("Inherit", "继承全局"),
    "common.on" => ("On", "开启"),
    "common.off" => ("Off", "关闭"),
    "common.enabled" => ("Enabled", "已启用"),
    "common.disabled" => ("Disabled", "已禁用"),
    "common.portable_mode" => ("Portable Mode", "便携模式"),
    "common.installed_mode" => ("Installed Mode", "安装模式"),

    // Devices View
    "devices.title" => ("Connected Devices", "已连接设备"),
    "devices.empty" => ("No Android devices detected. Connect via USB or Wi-Fi.", "未检测到 Android 设备，请通过 USB 或无线连接。"),
    "devices.mirror" => ("Mirror", "开始投屏"),
    "devices.mirror_embedded" => ("Mirror Embedded", "嵌入投屏"),
    "devices.pop_out" => ("Pop Out", "独立窗口"),
    "devices.dock" => ("Dock", "嵌入停靠"),
    "devices.stop_mirror" => ("Stop Mirror", "停止投屏"),
    "devices.wifi_connect" => ("Wi-Fi Connect", "无线连接"),
    "devices.wifi_ip_port" => ("IP:Port (e.g. 192.168.1.10:5555)", "IP:端口（例如 192.168.1.10:5555）"),
    "devices.tcpip" => ("Enable TCP/IP (5555)", "开启无线调试 (5555)"),
    "devices.pair" => ("Wireless Pairing", "无线配对"),
    "devices.pair_code" => ("Pairing Code", "配对码"),
    "devices.pair_qr" => ("Pair via QR Code", "扫码配对"),
    "devices.mdns_scan" => ("Scan mDNS", "扫描局域网设备"),
    "devices.disconnect" => ("Disconnect", "断开连接"),
    "devices.remark" => ("Remark", "设备备注"),
    "devices.state.device" => ("Online", "在线"),
    "devices.state.offline" => ("Offline", "离线"),
    "devices.state.unauthorized" => ("Unauthorized", "未授权"),
    "devices.state.bootloader" => ("Bootloader", "引导模式"),
    "devices.state.recovery" => ("Recovery", "恢复模式"),
    "devices.state.unknown" => ("Unknown", "未知"),
    "devices.group_control" => ("Group Control", "群控同步"),
    "devices.group_master" => ("Master", "主控"),
    "devices.group_follower" => ("Follower", "受控"),
    "devices.grid_layout" => ("Grid Layout", "网格布局"),
    "devices.batch_ops" => ("Batch Operations", "批量操作"),
    "devices.apps" => ("App Manager", "应用管理"),

    // Floating Control Bar (15+ controls)
    "control.switch" => ("App Switcher", "多任务"),
    "control.home" => ("Home", "主页"),
    "control.back" => ("Back", "返回"),
    "control.app" => ("Launch App", "启动应用"),
    "control.screen_off" => ("Screen Off", "息屏控制"),
    "control.notifications" => ("Notifications", "通知栏"),
    "control.power" => ("Power", "电源"),
    "control.rotation" => ("Rotate", "旋转屏幕"),
    "control.volume_up" => ("Volume Up", "音量加"),
    "control.volume_down" => ("Volume Down", "音量减"),
    "control.volume_mute" => ("Mute", "静音"),
    "control.screenshot" => ("Screenshot", "截图"),
    "control.reboot" => ("Reboot", "重启"),
    "control.install_apk" => ("Install APK", "安装 APK"),
    "control.files" => ("Files", "文件"),
    "control.terminal" => ("Terminal", "终端"),
    "control.gnirehtet" => ("Gnirehtet", "反向共享网络"),
    "control.group_control" => ("Group Sync", "群控"),
    "control.keymap" => ("Keymap", "键位映射"),
    "control.prev_page" => ("Previous", "上一页"),
    "control.next_page" => ("Next", "下一页"),

    // Preferences (9 Categories)
    "prefs.scope.global" => ("Global Defaults", "全局默认"),
    "prefs.scope.device" => ("Device Override", "单设备覆盖"),
    "prefs.cat.common" => ("Common", "通用设置"),
    "prefs.cat.video" => ("Video", "视频画面"),
    "prefs.cat.audio" => ("Audio", "音频设置"),
    "prefs.cat.window" => ("Window", "窗口外观"),
    "prefs.cat.device" => ("Device", "设备控制"),
    "prefs.cat.input" => ("Input", "输入交互"),
    "prefs.cat.record" => ("Record", "录屏录制"),
    "prefs.cat.camera" => ("Camera", "摄像头"),
    "prefs.cat.launch" => ("Launch & Virtual Display", "应用启动与虚拟屏"),

    // Common Settings Labels
    "prefs.common.theme" => ("Theme", "外观主题"),
    "prefs.common.theme.system" => ("Follow System", "跟随系统"),
    "prefs.common.theme.light" => ("Light", "浅色"),
    "prefs.common.theme.dark" => ("Dark", "深色"),
    "prefs.common.language" => ("Language", "界面语言"),
    "prefs.common.close_behavior" => ("Close Behavior", "关闭窗口行为"),
    "prefs.common.adb_host" => ("ADB Host", "ADB 主机"),
    "prefs.common.adb_port" => ("ADB Port", "ADB 端口"),
    "prefs.common.restart_adb" => ("Restart ADB Server", "重启 ADB 服务"),
    "prefs.common.adb_dir" => ("ADB Override Directory", "自定义 ADB 路径"),
    "prefs.common.scrcpy_dir" => ("Scrcpy Override Directory", "自定义 Scrcpy 路径"),
    "prefs.common.gnirehtet_dir" => ("Gnirehtet Override Directory", "自定义 Gnirehtet 路径"),
    "prefs.common.save_dir" => ("Default Save Directory", "默认保存目录"),
    "prefs.common.concurrency_limit" => ("Batch Concurrency Limit", "批量并发上限"),
    "prefs.common.auto_connect" => ("Auto-Connect Known Wireless Devices", "自动连接无线设备"),
    "prefs.common.auto_mirror" => ("Auto-Mirror on Connect", "连接后自动投屏"),
    "prefs.common.float_control" => ("Floating Control Bar", "悬浮控制栏"),
    "prefs.common.edge_hidden" => ("Edge Auto-Hide Floating Bar", "贴边自动隐藏控制栏"),
    "prefs.common.embedded_mirror" => ("Embedded Mirror Host (Windows)", "内嵌投屏宿主 (Windows)"),
    "prefs.common.win11_material" => ("Window Backdrop Material", "窗口背景材质"),
    "prefs.common.reduce_motion" => ("Reduce Motion", "减弱动态效果"),
    "prefs.common.reduce_transparency" => ("Reduce Transparency", "降低透明度"),
    "prefs.common.increase_contrast" => ("Increase Contrast", "增强对比度"),

    // Scrcpy Preference Labels (Selected Key Options)
    "prefs.video.max_size" => ("Max Resolution", "最大分辨率"),
    "prefs.video.bit_rate" => ("Video Bit Rate", "视频比特率"),
    "prefs.video.max_fps" => ("Max FPS", "最大帧率"),
    "prefs.video.codec" => ("Video Codec", "视频编码器"),
    "prefs.video.hwdec" => ("Hardware Decoding", "硬件解码"),
    "prefs.audio.no_audio" => ("Disable Audio", "禁用音频"),
    "prefs.audio.source" => ("Audio Source", "音频源"),
    "prefs.audio.codec" => ("Audio Codec", "音频编码"),
    "prefs.window.borderless" => ("Borderless Window", "无边框窗口"),
    "prefs.window.always_on_top" => ("Always on Top", "窗口置顶"),
    "prefs.window.fullscreen" => ("Fullscreen", "全屏启动"),
    "prefs.device.stay_awake" => ("Stay Awake", "保持唤醒"),
    "prefs.device.turn_screen_off" => ("Turn Screen Off", "投屏时息屏"),
    "prefs.device.show_touches" => ("Show Touches", "显示触摸点"),
    "prefs.input.no_control" => ("Read-Only (No Control)", "仅观看（禁用控制）"),
    "prefs.input.keyboard" => ("Keyboard Mode", "键盘模式"),
    "prefs.input.mouse" => ("Mouse Mode", "鼠标模式"),
    "prefs.record.path" => ("Record Output Path", "录屏输出路径"),
    "prefs.record.format" => ("Record Format", "录制格式"),
    "prefs.camera.facing" => ("Camera Facing", "摄像头朝向"),
    "prefs.launch.new_display" => ("New Virtual Display", "新建虚拟显示器"),
    "prefs.launch.start_app" => ("Start App", "启动指定应用"),
    "prefs.launch.flex_display" => ("Flex Display", "自适应虚拟屏"),

    // File Manager
    "files.title" => ("Device File Manager", "设备文件管理器"),
    "files.upload" => ("Upload", "上传"),
    "files.download" => ("Download", "下载"),
    "files.new_folder" => ("New Folder", "新建文件夹"),
    "files.bookmark.dcim" => ("DCIM / Photos", "相册 (DCIM)"),
    "files.bookmark.download" => ("Downloads", "下载目录"),
    "files.bookmark.android_data" => ("Android/data", "应用数据"),

    // Terminal
    "terminal.title" => ("ADB Interactive Terminal", "ADB 交互式终端"),
    "terminal.send" => ("Run", "执行"),
    "terminal.clear" => ("Clear", "清空"),
    "terminal.copy" => ("Copy Output", "复制输出"),

    // Automation & Keymap
    "automation.title" => ("Automation Workflows", "自动化工作流"),
    "automation.run" => ("Run Workflow", "运行工作流"),
    "automation.stop" => ("Abort", "终止"),
    "automation.cron" => ("Cron Schedule", "定时计划"),
    "automation.batch" => ("Batch Execution", "批量执行"),
    "keymap.edit_mode" => ("Edit Keymap", "编辑键位"),
    "keymap.play_mode" => ("Play Mode", "游戏模式"),

    // Copilot & MCP
    "copilot.title" => ("AI Copilot", "AI 助手"),
    "copilot.send" => ("Send", "发送"),
    "copilot.provider" => ("Model Provider", "模型服务商"),
    "copilot.permission_tier" => ("Tool Permission Tier", "工具权限等级"),
    "copilot.permission.readonly" => ("Read Only", "只读"),
    "copilot.permission.interactive" => ("Interactive", "交互控制"),
    "copilot.permission.full" => ("Full Control", "完全控制"),
    "mcp.http_server" => ("Local MCP HTTP/SSE Server", "本地 MCP HTTP/SSE 服务"),
    "mcp.http_port" => ("HTTP Port", "HTTP 端口"),
    "mcp.stdio_hint" => ("Headless stdio mode: escrcpy-rs --mcp-stdio", "无头 stdio 模式：escrcpy-rs --mcp-stdio"),

    // About
    "about.title" => ("About escrcpy-rs", "关于 escrcpy-rs"),
    "about.license" => ("MIT License", "MIT 开源协议"),
}
