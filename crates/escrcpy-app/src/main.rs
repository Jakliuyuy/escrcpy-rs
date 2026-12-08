#![cfg_attr(
    all(not(debug_assertions), target_os = "windows"),
    windows_subsystem = "windows"
)]

use std::sync::Arc;

use escrcpy_adb::AdbClient;
use escrcpy_config::{AppPaths, ConfigStore};
use escrcpy_mcp::{McpServer, ToolContext};
use tokio_util::sync::CancellationToken;
use tracing_subscriber::EnvFilter;

use escrcpy_app::{app, theme};

fn init_tracing_stderr() {
    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("info,wgpu=warn,naga=warn,iced_wgpu=warn"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(false)
        .try_init();
}

fn run_headless_mcp_stdio() -> Result<(), Box<dyn std::error::Error>> {
    init_tracing_stderr();
    let rt = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    rt.block_on(async {
        let paths = AppPaths::resolve()?;
        let store = ConfigStore::load(&paths).unwrap_or_else(|_| ConfigStore {
            paths: paths.clone(),
            config: Default::default(),
        });
        let adb = Arc::new(AdbClient::from_config(&store.config.common, &store.paths));
        // Smart reuse: ensure ADB server if resolvable, but never fail stdio startup if offline.
        let _ = adb.ensure_server().await;

        let ctx = Arc::new(ToolContext {
            adb,
            permission_tier: store.config.common.mcp_permission,
            headless: true,
            confirm_prompt: None,
            cancel: CancellationToken::new(),
        });
        McpServer::run_stdio(ctx).await?;
        Ok::<(), Box<dyn std::error::Error>>(())
    })?;
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    if std::env::args().any(|arg| arg == "--mcp-stdio") {
        return run_headless_mcp_stdio();
    }

    init_tracing_stderr();

    iced::daemon(app::boot, app::update, app::view)
        .title(app::title)
        .theme(app::theme)
        .style(app::style)
        .subscription(app::subscription)
        .font(theme::INTER_REGULAR_BYTES)
        .font(theme::INTER_MEDIUM_BYTES)
        .font(theme::INTER_SEMIBOLD_BYTES)
        .font(theme::INTER_BOLD_BYTES)
        .default_font(theme::FONT_REGULAR)
        .antialiasing(true)
        .run()?;

    Ok(())
}
