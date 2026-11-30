//! 服务引导：把「会话根 → 模型目录 → `AppState` → 监听」这套启动流程从 `main.rs`
//! 抽出来，供两种宿主共用：
//!
//! * `toiler-server` CLI（`main.rs`）
//! * `toiler-desktop` 的 Tauri 单进程壳（阶段 4，跑在 Tauri 自己的 tokio runtime 上）
//!
//! 这里只做与协议无关的事：路径、默认值、state 组装、端口绑定、优雅退出。
//! 路由（含静态资源）由宿主自己组合，见 [`crate::routes::router`]。

use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use tokio::net::TcpListener;
use tokio::sync::oneshot;

use crate::catalog::ModelCatalog;
use crate::state::AppState;

/// 默认会话根：`<toilerHome>/sessions`（即 `~/.agents/toiler/sessions`）。
///
/// 首次启动时 [`crate::paths::seed_from_pi_if_needed`] 会把 pi 的会话复制一份
/// 过来，所以「历史会话立刻可见」这一点不变，只是副本归 toiler 自己管。
pub fn default_sessions_root() -> Result<PathBuf> {
    Ok(crate::paths::sessions_dir())
}

/// 会用到的环境变量（CLI 与桌面壳共享，保证两边行为一致）。
pub fn sessions_root_from_env() -> Result<PathBuf> {
    Ok(crate::paths::sessions_dir())
}

/// 从最近的会话文件里读最后一个 `model_change`（= 上次用的模型）。
pub fn last_used_model(sessions_root: &Path) -> Option<(String, String)> {
    let mut newest: Option<(std::time::SystemTime, PathBuf)> = None;
    for dir in std::fs::read_dir(sessions_root).ok()?.flatten() {
        let path = dir.path();
        if !path.is_dir() {
            continue;
        }
        for file in std::fs::read_dir(&path).ok()?.flatten() {
            let p = file.path();
            if p.extension().map_or(true, |e| e != "jsonl") {
                continue;
            }
            let Ok(meta) = file.metadata() else { continue };
            let Ok(modified) = meta.modified() else {
                continue;
            };
            if newest.as_ref().map(|(t, _)| modified > *t).unwrap_or(true) {
                newest = Some((modified, p));
            }
        }
    }
    let (_, path) = newest?;
    let text = std::fs::read_to_string(path).ok()?;
    let mut found: Option<(String, String)> = None;
    for line in text.lines().rev().take(400) {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(line) else {
            continue;
        };
        match value.get("type").and_then(|v| v.as_str()) {
            Some("model_change") => {
                let provider = value.get("provider").and_then(|v| v.as_str())?;
                let model_id = value.get("modelId").and_then(|v| v.as_str())?;
                found = Some((provider.to_string(), model_id.to_string()));
                break;
            }
            Some("message") => {
                // 更实时的线索：assistant 消息自带 provider/model
                let message = value.get("message");
                if message.and_then(|m| m.get("role")).and_then(|r| r.as_str()) == Some("assistant")
                {
                    let provider = message
                        .and_then(|m| m.get("provider"))
                        .and_then(|v| v.as_str());
                    let model_id = message
                        .and_then(|m| m.get("model"))
                        .and_then(|v| v.as_str());
                    if let (Some(provider), Some(model_id)) = (provider, model_id) {
                        found = Some((provider.to_string(), model_id.to_string()));
                        break;
                    }
                }
            }
            _ => {}
        }
    }
    found
}

/// 启动参数。`default_cwd` 为空时退回进程当前目录。
#[derive(Debug, Clone)]
pub struct BootOptions {
    pub sessions_root: PathBuf,
    pub default_cwd: Option<PathBuf>,
}

impl BootOptions {
    /// 从环境变量推导（`TOILER_SESSIONS_ROOT`，其余同 CLI 默认）。
    pub fn from_env() -> Result<Self> {
        Ok(Self {
            sessions_root: sessions_root_from_env()?,
            default_cwd: None,
        })
    }
}

/// 建目录 → 载模型目录 → 补「上次用的模型」→ 组装 `AppState`。
///
/// 这是唯一一处创建会话根的地方：桌面壳与 CLI 都走它，避免两边各建一次。
pub fn prepare_state(options: &BootOptions) -> Result<AppState> {
    // 共享目录不依赖 pi 是否安装，也不随 Toiler 专属目录覆盖项改变。
    let user_skills = crate::paths::user_skills_dir();
    if let Err(error) = std::fs::create_dir_all(&user_skills) {
        tracing::warn!(path = %user_skills.display(), "创建共享技能目录失败（继续启动）：{error}");
    }

    // 首次启动：把 pi 的配置与会话复制一份到 `~/.agents/toiler/`。
    //
    // 必须在载入 models.json 之前做 —— 否则第一次启动会读到空的配置目录，
    // 表现为「模型列表是空的、要重填 API Key」。
    match crate::paths::seed_from_pi_if_needed() {
        Ok(report) if report.acted => {
            tracing::info!(
                "已从 {} 初始化 {}（配置 {} 个、会话 {} 个；旧文件保留）",
                crate::paths::legacy_pi_agent_dir().display(),
                crate::paths::toiler_home().display(),
                report.configs.len(),
                report.sessions
            );
        }
        Ok(_) => {}
        Err(error) => {
            tracing::warn!("初始化配置目录失败（继续启动）：{error}");
        }
    }

    std::fs::create_dir_all(&options.sessions_root)
        .with_context(|| format!("创建会话根 {} 失败", options.sessions_root.display()))?;

    // 启动时探测一次本机 git：缺失时后续所有 git 调用直接短路，不再 spawn
    // 进程，日志里也留一条可排查的记录（Git 面板会换成安装提示）。
    crate::gitsvc::probe_git();

    let mut catalog = ModelCatalog::load()?;
    catalog.apply_default_hint(last_used_model(&options.sessions_root));
    let default_cwd = options
        .default_cwd
        .clone()
        .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/")));
    // `with_default_projects` 会把项目库指向 `<appDir>/work.sqlite`，
    // 并在首次启动时从旧的 `<agentDir>/pi.sqlite` 导入项目与选中项。
    Ok(AppState::with_cwd(&options.sessions_root, catalog, default_cwd).with_default_projects())
}

/// 绑定监听地址。`port = 0` 表示让内核分配（桌面壳用，避免抢用户的 8787）。
pub async fn bind(host: &str, port: u16) -> Result<(TcpListener, SocketAddr)> {
    let addr: SocketAddr = format!("{host}:{port}")
        .parse()
        .with_context(|| format!("解析监听地址 {host}:{port} 失败"))?;
    let listener = TcpListener::bind(addr)
        .await
        .with_context(|| format!("绑定 {addr} 失败"))?;
    let local = listener.local_addr().context("读取本地监听地址失败")?;
    Ok((listener, local))
}

/// 一直服务到 `shutdown` 收到信号（或调用方 drop 掉 receiver）。
///
/// 不走 `tokio::spawn`：桌面壳自己决定把 future 交给哪个 runtime。
pub async fn serve(
    listener: TcpListener,
    app: axum::Router,
    shutdown: oneshot::Receiver<()>,
) -> Result<()> {
    // 带上 peer 地址：`qoder-cn` 的本机转发端点靠它判断「调用方是不是本机」
    // （见 `qoder_cn::proxy`），没有 ConnectInfo 就只能靠路径里的令牌。
    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        let _ = shutdown.await;
    })
    .await
    .context("axum 服务异常退出")
}

/// 打包好的日志（CLI 与桌面壳共用同一套 tracing 过滤规则）。
pub fn init_tracing() {
    // 默认过滤器要同时盖住两个 crate：`toiler_server` 是 axum 服务，
    // `toiler_desktop_lib` 是桌面壳（它的「前端产物 …（已嵌入）」那条日志
    // 就在后者里）。只写 toiler_server 会让桌面壳启动后日志一片空白，
    // run-desktop.sh 把日得写进 .toiler-local/desktop.log，排查时看不到东西。
    let filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "toiler_server=info,toiler_desktop_lib=info,tower_http=warn".into());
    let _ = tracing_subscriber::fmt().with_env_filter(filter).try_init();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_sessions_root_lives_under_toiler_home() {
        // 只测纯函数分支，避免改进程环境导致并发测试互相影响。
        let root = default_sessions_root().unwrap();
        assert_eq!(root.file_name().unwrap(), "sessions");
        assert_eq!(root.parent().unwrap(), crate::paths::toiler_home());
    }

    #[test]
    fn prepare_state_creates_directories_and_loads_global_skill() {
        // 独立进程模拟首次启动，覆盖主目录与应用数据，不修改并行测试的环境。
        const FIXTURE_HOME: &str = "TOILER_TEST_BOOT_FIXTURE_HOME";
        if let Some(home) = std::env::var_os(FIXTURE_HOME) {
            let home = PathBuf::from(home);
            let options = BootOptions {
                sessions_root: home.join("separate-sessions"),
                default_cwd: Some(home.join("project")),
            };
            std::fs::create_dir_all(options.default_cwd.as_ref().unwrap()).unwrap();
            let user_skills = home.join(".agents/skills");
            assert_eq!(crate::paths::home_dir(), home);
            assert!(!user_skills.exists());
            let state = prepare_state(&options).expect("准备 state");
            assert!(options.sessions_root.is_dir());
            assert!(user_skills.is_dir());
            assert_eq!(state.default_cwd(), options.default_cwd.as_ref().unwrap());

            let skill_dir = user_skills.join("elk-query");
            std::fs::create_dir(&skill_dir).unwrap();
            let file = skill_dir.join("SKILL.MD");
            std::fs::write(
                &file,
                "---\r\nname: elk-query\r\ndescription: 查询日志\r\n---\r\n日志技能\r\n",
            )
            .unwrap();
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();
            let found = runtime.block_on(crate::skills::load(state.default_cwd(), false));
            let loaded = found.get("elk-query").expect("应发现全局技能");
            assert_eq!(loaded.origin, crate::skills::Origin::User);
            assert_eq!(Path::new(&loaded.skill.file_path), file);
            return;
        }

        let fixture = tempfile::tempdir().unwrap();
        let home = fixture.path().join("user profile");
        let mut command = std::process::Command::new(std::env::current_exe().unwrap());
        command
            .args([
                "--exact",
                "boot::tests::prepare_state_creates_directories_and_loads_global_skill",
            ])
            .env(FIXTURE_HOME, &home)
            .env_remove("AGENTS_HOME")
            .env_remove("TOILER_AGENT_DIR")
            .env("TOILER_HOME", fixture.path().join("app-data"))
            .env("TOILER_MODELS", fixture.path().join("models.json"))
            .env("PI_CODING_AGENT_DIR", fixture.path().join("missing-pi"));
        #[cfg(windows)]
        command.env_remove("HOME").env("USERPROFILE", &home);
        #[cfg(not(windows))]
        command.env("HOME", &home);
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        );
        assert!(home.join(".agents/skills/elk-query/SKILL.MD").is_file());
    }
}
