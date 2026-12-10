//! `POST /api/version-upgrade` 的契约与安全边界。
//!
//! 这条路由**会创建提交和标签**，属于高权限写操作，所以除了 `Trusted`
//!（Host + Origin 同源）之外还有一道「进程必须是桌面壳」的闸门：环境里要有
//! `PI_WEB_DESKTOP_API_ORIGIN`，它只有 Tauri 壳会注入，命令行直启的
//! `toiler-server` 没有。
//!
//! ## 这份测试曾经掩盖过一个真实缺陷
//!
//! 早先的实现要求请求 `Origin` **字符串等于** `tauri://localhost`，而这份测试
//! 就用手工构造的 `Origin: tauri://localhost` 去断言「桌面壳放行」。但桌面窗口
//! 根本不发这个值 —— `create_main_window` 用
//! `WebviewUrl::External("http://127.0.0.1:<port>")` 加载页面，窗口里页面的
//! origin 是那个回环地址。于是**功能在它唯一被允许的地方恒为 403**，而测试全绿。
//!
//! 现在 [`desktop_window_request_shape_is_allowed`] 专门盯这一点：它发出的
//! Origin 就是桌面窗口真实会发的回环地址，不带任何伪造的 `tauri://`。
//!
//! 桌面 WebView 和手机代理都使用回环 Origin；后者由代理追加标记头来区分。

#![allow(clippy::await_holding_lock)]

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use std::path::PathBuf;
use toiler_server::{
    auth::AuthStore, catalog::ModelCatalog, models_json::ModelsFile, projects::ProjectStore,
    routes, settings::SettingsFile, state::AppState, trust::TrustStore,
};
use tower::ServiceExt;

/// 测试里服务绑定的回环地址；`Host` 与桌面窗口的 `Origin` 都用它。
const LOOPBACK: &str = "127.0.0.1:30141";

/// 与 `toiler-desktop/src/lib.rs` 的 `DESKTOP_API_ORIGIN` 一致。
///
/// 注意它**只**用来模拟「壳进程里的那个环境变量」，不再是期望的请求 `Origin`。
const DESKTOP_ENV: &str = "tauri://localhost";

fn fixture(tag: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "toiler-verup-{tag}-{}",
        uuid::Uuid::new_v4().simple()
    ));
    std::fs::create_dir_all(&path).unwrap();
    path
}

/// `cwd` 要拼进查询串，必须是纯 ASCII 路径。
///
/// macOS 的 `temp_dir()` 是 `/var/folders/<id>/T/…`（纯 ASCII，可用），但为了
/// 不让断言依赖用户名或临时目录形状，这里再校验一次并给出可读的失败原因。
fn ascii_cwd(path: &std::path::Path) -> String {
    let text = path.to_string_lossy().to_string();
    assert!(text.is_ascii(), "测试路径必须纯 ASCII：{text}");
    text
}

fn app(cwd: &std::path::Path) -> axum::Router {
    let catalog = ModelCatalog::from_config(json!({"providers": {}}), None).unwrap();
    app_with_catalog(cwd, catalog)
}

fn app_with_catalog(cwd: &std::path::Path, catalog: ModelCatalog) -> axum::Router {
    // 允许根要包含 cwd，否则请求会先被「不在允许范围」挡掉。
    let state = AppState::with_cwd(cwd.join("sessions"), catalog, cwd)
        .with_stores(
            AuthStore::new(cwd.join("auth.json")),
            ModelsFile::at(cwd.join("models.json")),
            SettingsFile::at(cwd.join("settings.json")),
            ProjectStore::at(cwd.join("work.sqlite")),
            TrustStore::at(cwd.join("trust.json")),
        )
        .with_binding("127.0.0.1", 30141);
    routes::router(state)
}

/// 桌面壳环境变量是进程级的，测试之间会互相影响，用互斥体串行。
///
/// poison 掉也要继续：环境变量在 drop 里会被还原，前一个测试失败不该让其余
/// 全挂（否则真正的首个失败会被淹没在一片 PoisonError 里）。
static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// 取串行锁。
///
/// 锁保护的是进程级环境变量，整个测试期间（含若干次 `await`）都必须保持独占，
/// 否则别的测试会在中途改掉 `PI_WEB_DESKTOP_API_ORIGIN`。改用 async 锁没有意义 ——
/// 环境变量本身就是进程全局的同步状态。因此本文件整体允许
/// `clippy::await_holding_lock`（见文件头的 `#![allow]`）。
fn acquire_env() -> std::sync::MutexGuard<'static, ()> {
    ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

struct DesktopEnv(Option<std::ffi::OsString>);

impl DesktopEnv {
    fn set(value: &str) -> Self {
        let previous = std::env::var_os("PI_WEB_DESKTOP_API_ORIGIN");
        std::env::set_var("PI_WEB_DESKTOP_API_ORIGIN", value);
        Self(previous)
    }
    fn unset() -> Self {
        let previous = std::env::var_os("PI_WEB_DESKTOP_API_ORIGIN");
        std::env::remove_var("PI_WEB_DESKTOP_API_ORIGIN");
        Self(previous)
    }
}

impl Drop for DesktopEnv {
    fn drop(&mut self) {
        match self.0.take() {
            Some(value) => std::env::set_var("PI_WEB_DESKTOP_API_ORIGIN", value),
            None => std::env::remove_var("PI_WEB_DESKTOP_API_ORIGIN"),
        }
    }
}

async fn post(
    router: axum::Router,
    uri: &str,
    body: Value,
    origin: Option<&str>,
) -> (StatusCode, Value) {
    let mut builder = Request::builder()
        .method("POST")
        .uri(uri)
        .header("host", LOOPBACK)
        .header("content-type", "application/json");
    if let Some(origin) = origin {
        builder = builder.header("origin", origin);
    }
    let request = builder
        .body(Body::from(serde_json::to_vec(&body).unwrap()))
        .unwrap();
    let response = router.oneshot(request).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    (status, value)
}

fn preview_body() -> Value {
    json!({ "level": "patch", "dryRun": true })
}

/// **核心安全断言**：没有桌面壳环境变量时（命令行直启的 `toiler-server`），
/// 即使 Origin 与 Host 完全同源也必须 403。
#[tokio::test]
async fn rejects_when_not_running_in_desktop_shell() {
    let _guard = acquire_env();
    let _env = DesktopEnv::unset();
    let root = fixture("no-shell");
    let url = format!("/api/version-upgrade?cwd={}", ascii_cwd(&root));

    // 请求形状与桌面窗口完全一致，唯一的差别是进程里没有那个环境变量。
    let origin = format!("http://{LOOPBACK}");
    let (status, body) = post(app(&root), &url, preview_body(), Some(&origin)).await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{body}");
    assert!(
        body["error"].as_str().unwrap_or_default().contains("桌面"),
        "{body}"
    );
}

/// **回归用例**：桌面窗口真实发出的请求形状必须放行。
///
/// 桌面窗口加载的是 `http://127.0.0.1:<port>`，所以它发出的 `Origin` 就是这个
/// 回环地址，绝不是 `tauri://localhost`。旧实现按后者的字符串相等判定，导致三个
/// 按钮在桌面里恒为 403 —— 这个用例就是守着那个缺陷不再复发。
#[tokio::test]
async fn desktop_window_request_shape_is_allowed() {
    let _guard = acquire_env();
    let _env = DesktopEnv::set(DESKTOP_ENV);
    let root = fixture("desktop-shape");
    let url = format!("/api/version-upgrade?cwd={}", ascii_cwd(&root));

    let origin = format!("http://{LOOPBACK}");
    let (status, body) = post(app(&root), &url, preview_body(), Some(&origin)).await;

    // 已穿过闸门：这里不是 Git 仓库，所以业务层报「不是 Git 仓库」。
    assert_ne!(status, StatusCode::FORBIDDEN, "{body}");
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"].as_str().unwrap_or_default().contains("Git"),
        "{body}"
    );
}

/// 跨站 `Origin` 仍被 Host / Origin 校验挡住。
#[tokio::test]
async fn foreign_origin_is_rejected_by_the_trusted_layer() {
    let _guard = acquire_env();
    let _env = DesktopEnv::set(DESKTOP_ENV);
    let root = fixture("foreign-origin");
    let url = format!("/api/version-upgrade?cwd={}", ascii_cwd(&root));

    for origin in ["https://abc.trycloudflare.com", "http://192.168.1.5:8787"] {
        let (status, body) = post(app(&root), &url, preview_body(), Some(origin)).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "origin={origin}: {body}");
    }
}

/// 手机代理的请求即使与桌面窗口同源，也不能触发模型或 Git 操作。
#[tokio::test]
async fn rejects_remote_client_with_loopback_origin() {
    let _guard = acquire_env();
    let _env = DesktopEnv::set(DESKTOP_ENV);
    let root = fixture("remote-client");
    let request = Request::post(format!("/api/version-upgrade?cwd={}", ascii_cwd(&root)))
        .header("host", LOOPBACK)
        .header("origin", format!("http://{LOOPBACK}"))
        .header("content-type", "application/json")
        .header("x-toiler-remote-client", "1")
        .body(Body::from(
            json!({"level":"patch", "dryRun":true, "useModel":true}).to_string(),
        ))
        .unwrap();
    let response = app(&root).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    std::fs::remove_dir_all(root).unwrap();
}

/// 模拟模型为非内置发布布局生成改动，确认使用缓存中同一份方案，不再请求模型。
#[tokio::test]
async fn model_preview_and_confirmation_use_the_same_edits() {
    use rpi_ai::{
        AssistantMessage, AssistantMessageEvent, AssistantMessageEventStream, Content, Context,
        DoneReason, Model, Provider, SimpleStreamOptions, StopReason,
    };
    use std::sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    };

    struct TestProvider {
        model: Model,
        calls: Arc<AtomicUsize>,
    }

    #[async_trait::async_trait]
    impl Provider for TestProvider {
        fn id(&self) -> &str {
            "stub"
        }
        fn models(&self) -> &[Model] {
            std::slice::from_ref(&self.model)
        }

        async fn stream_simple(
            &self,
            model: &Model,
            _context: &Context,
            options: &SimpleStreamOptions,
        ) -> AssistantMessageEventStream {
            let reply = match self.calls.fetch_add(1, Ordering::Relaxed) {
                0 => r#"{"paths":["release.properties"]}"#,
                1 => {
                    r#"{"current":"1.2.3","edits":[{"path":"release.properties","before":"app_revision=1.2.3","after":"app_revision={{next_version}}"}]}"#
                }
                _ => panic!("确认时不得调用模型"),
            };
            let (mut producer, stream) =
                rpi_ai::event_stream::create_assistant_message_event_stream_with_cancellation(
                    &options.signal,
                );
            let mut message = AssistantMessage::terminal(
                model.api.clone(),
                model.provider.clone(),
                model.id.clone(),
                StopReason::Stop,
                "",
                0,
            );
            message.error_message = None;
            message.content = vec![Content::text(reply)];
            tokio::spawn(async move {
                let _ = producer
                    .push(AssistantMessageEvent::Done {
                        reason: DoneReason::Stop,
                        message,
                    })
                    .await;
            });
            stream
        }
    }

    let _guard = acquire_env();
    let _env = DesktopEnv::set(DESKTOP_ENV);
    let fixture = tempfile::tempdir().unwrap();
    let root = fixture.path();
    let file = root.join("release.properties");
    std::fs::write(&file, "app_revision=1.2.3\n").unwrap();
    let git = |args: &[&str]| {
        toiler_server::gitsvc::run_git(root, args, std::time::Duration::from_secs(5)).unwrap()
    };
    git(&["init"]);
    git(&["config", "user.name", "Toiler Test"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "core.hooksPath", ".git/no-hooks"]);
    git(&["config", "core.autocrlf", "false"]);
    git(&["add", "-f", "release.properties"]);
    git(&["-c", "commit.gpgsign=false", "commit", "-m", "初始提交"]);

    let mut catalog = ModelCatalog::from_config(
        json!({"providers":{"stub":{
            "api":"openai-completions", "baseUrl":"https://example.invalid/v1", "apiKey":"test-key",
            "models":[{"id":"stub"}]
        }}}),
        None,
    )
    .unwrap();
    let calls = Arc::new(AtomicUsize::new(0));
    catalog.providers = vec![Arc::new(TestProvider {
        model: catalog.model_for("stub", "stub").unwrap().clone(),
        calls: calls.clone(),
    })];
    let app = app_with_catalog(root, catalog);
    let url = format!("/api/version-upgrade?cwd={}", ascii_cwd(root));
    let origin = format!("http://{LOOPBACK}");
    let (status, preview) = post(
        app.clone(),
        &url,
        json!({"level":"major", "dryRun":true, "useModel":true}),
        Some(&origin),
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{preview}");
    assert_eq!(preview["version"], "2.0.0");
    assert_eq!(preview["replacements"][0]["after"], "app_revision=2.0.0");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "app_revision=1.2.3\n"
    );
    let (status, result) = post(app, &url, json!({"level":"major", "dryRun":false, "useModel":true,
        "expectedHead":preview["head"], "expectedVersion":preview["version"], "expectedPlan":preview["planId"]}), Some(&origin)).await;
    assert_eq!(status, StatusCode::OK, "{result}");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "app_revision=2.0.0\n"
    );
    assert_eq!(git(&["rev-parse", "refs/tags/v2.0.0"]), result["commit"]);
    assert_eq!(calls.load(Ordering::Relaxed), 2);
}

/// 参数校验：缺 cwd / 相对路径 / 不存在目录都回 400，且都在桌面壳闸门之后。
#[tokio::test]
async fn validates_cwd_arguments() {
    let _guard = acquire_env();
    let _env = DesktopEnv::set(DESKTOP_ENV);
    let root = fixture("cwd-args");
    let origin = format!("http://{LOOPBACK}");

    let (status, body) = post(
        app(&root),
        "/api/version-upgrade",
        preview_body(),
        Some(&origin),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");

    let (status, body) = post(
        app(&root),
        "/api/version-upgrade?cwd=relative/path",
        preview_body(),
        Some(&origin),
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    assert!(
        body["error"]
            .as_str()
            .unwrap_or_default()
            .contains("绝对路径"),
        "{body}"
    );

    let missing = std::env::temp_dir().join("toiler-verup-definitely-missing-dir");
    let url = format!("/api/version-upgrade?cwd={}", ascii_cwd(&missing));
    let (status, _) = post(app(&root), &url, preview_body(), Some(&origin)).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}

/// 请求体必须严格：未知字段、非法 level 都拒绝（`deny_unknown_fields`）。
#[tokio::test]
async fn rejects_malformed_bodies() {
    let _guard = acquire_env();
    let _env = DesktopEnv::set(DESKTOP_ENV);
    let root = fixture("bodies");
    let url = format!("/api/version-upgrade?cwd={}", ascii_cwd(&root));
    let origin = format!("http://{LOOPBACK}");

    // 非法 level：serde 反序列化失败 → axum 回 422。
    let (status, _) = post(
        app(&root),
        &url,
        json!({ "level": "bogus", "dryRun": true }),
        Some(&origin),
    )
    .await;
    assert!(
        status == StatusCode::UNPROCESSABLE_ENTITY || status == StatusCode::BAD_REQUEST,
        "{status}"
    );

    // 未知字段。
    let (status, _) = post(
        app(&root),
        &url,
        json!({ "level": "patch", "dryRun": true, "command": "rm -rf /" }),
        Some(&origin),
    )
    .await;
    assert!(
        status == StatusCode::UNPROCESSABLE_ENTITY || status == StatusCode::BAD_REQUEST,
        "{status}"
    );
}
