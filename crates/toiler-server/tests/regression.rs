//! 阶段 5 回归：把 pi 前端测试断言的接口行为固化成 Rust 契约。
//!
//! 这里**不复刻** pi 的测试文件（那些断言针对 TS 源码，这里没有意义），而是把
//! 「前端真的依赖的行为」逐条落成对 Router 的断言。每条用例的注释都写着它对应
//! 前端的哪一处用法，出问题时能直接反查。
//!
//! 覆盖范围（按前端调用频率排序）：
//! 1. `/api/files` 的六种 `type` —— 文件面板、查看器、Markdown 内嵌图全靠它
//! 2. `/api/files` 写侧 —— 编辑器保存、重命名、拖拽上传
//! 3. `/api/mobile/access` + `/api/mobile/pair` —— 设置页的「手机访问」
//! 4. `/api/sessions*` 的字段与分页
//! 5. `/api/models` / `/api/projects` / `/api/cwd/validate`

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode};
use http_body_util::BodyExt;
use serde_json::{json, Value};
use tower::ServiceExt;

use toiler_server::{catalog::ModelCatalog, routes, state::AppState};

// ============================================================================
// 脚手架
// ============================================================================

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).to_string()
    }

    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|error| {
            panic!("响应不是 JSON（{error}）：{}", self.text());
        })
    }

    fn header(&self, name: &str) -> Option<&str> {
        self.headers.get(name).and_then(|value| value.to_str().ok())
    }
}

/// 改进程级环境变量的测试要串行跑。
///
/// `cargo test` 默认多线程，而 `TOILER_AGENT_DIR` / `TOILER_NPM` 是全局的：
/// 一个测试把它们指向临时目录的窗口期内，邻接测试会跟着读到那个值（曾经让
/// `mobile_access_and_pair_share_one_contract` 偶发失败）。需要隔离目录的测试持有
/// 这把锁，改完立刻恢复。
static ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// SeasonalIllustration：空白页需要本地四立季节与下次切换时刻，不读取用户配置。
#[tokio::test]
async fn empty_chat_season_uses_shared_calendar_and_disables_http_caching() {
    let dir = fixture_root("empty-chat-season");
    let router = app_with_agent_dir(&dir, &dir, Some(&dir));
    let response = router
        .oneshot(
            Request::builder()
                .uri("/api/appearance/season")
                .header("host", "127.0.0.1:30141")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()["cache-control"], "no-store");
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    let body: Value = serde_json::from_slice(&bytes).unwrap();
    assert!(["spring", "summer", "autumn", "winter"].contains(&body["season"].as_str().unwrap()));
    let server_time = body["serverTime"].as_u64().unwrap();
    let next_change = body["nextChangeAt"].as_u64().unwrap();
    assert!(next_change > server_time);
    let snapshot = toiler_server::seasons::Calendar::default()
        .snapshot(std::time::UNIX_EPOCH + std::time::Duration::from_millis(server_time))
        .unwrap();
    assert_eq!(body, serde_json::to_value(snapshot).unwrap());
    assert!(!dir.join("settings.json").exists());
    assert!(!dir.join("work.sqlite").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

fn env_guard() -> std::sync::MutexGuard<'static, ()> {
    ENV_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn fixture_root(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "toiler-regress-{tag}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn app(sessions_root: &Path, cwd: &Path) -> axum::Router {
    app_with_agent_dir(sessions_root, cwd, None)
}

/// 建一个 Router。
///
/// `agent_dir` 给定时，项目库（`work.sqlite`）、`settings.json`、`trust.json` 等
/// **全部指到那个隔离目录**。这一步不能省：默认的 `ProjectStore::default()` 指向
/// 用户真实的 `~/.agents/toiler/work.sqlite`，`POST /api/cwd/validate` 会往里
/// 登记项目 —— 阶段 5 第一次跑契约测试时就污染过用户 18 条项目记录（已清理）。
fn app_with_agent_dir(sessions_root: &Path, cwd: &Path, agent_dir: Option<&Path>) -> axum::Router {
    let catalog = ModelCatalog::from_config(json!({ "providers": {} }), None).unwrap();
    let mut state =
        AppState::with_cwd(sessions_root, catalog, cwd).with_binding("127.0.0.1", 30141);
    if let Some(dir) = agent_dir {
        state = state.with_stores(
            toiler_server::auth::AuthStore::new(dir.join("auth.json")),
            toiler_server::models_json::ModelsFile::at(dir.join("models.json")),
            toiler_server::settings::SettingsFile::at(dir.join("settings.json")),
            toiler_server::projects::ProjectStore::at(dir.join("work.sqlite")),
            toiler_server::trust::TrustStore::at(dir.join("trust.json")),
        );
    }
    routes::router(state)
}

/// 同 [`app_with_agent_dir`]，但模型目录取自 `agent_dir/models.json` 的实际内容。
///
/// `app_with_agent_dir` 用的是空目录（只关心静态站与 files 接口），而
/// 「默认模型 / 可见范围」这类行为必须真的能解析到模型 —— 光写文件不够，
/// `ModelCatalog` 是启动时一次性构建的。
fn app_with_models_from_agent_dir(
    sessions_root: &Path,
    cwd: &Path,
    agent_dir: &Path,
) -> axum::Router {
    let text = std::fs::read_to_string(agent_dir.join("models.json")).unwrap();
    let raw: Value = serde_json::from_str(&text).unwrap();
    let catalog = ModelCatalog::from_config(raw, Some(agent_dir.join("models.json"))).unwrap();
    let state = AppState::with_cwd(sessions_root, catalog, cwd)
        .with_binding("127.0.0.1", 30141)
        .with_stores(
            toiler_server::auth::AuthStore::new(agent_dir.join("auth.json")),
            toiler_server::models_json::ModelsFile::at(agent_dir.join("models.json")),
            toiler_server::settings::SettingsFile::at(agent_dir.join("settings.json")),
            toiler_server::projects::ProjectStore::at(agent_dir.join("work.sqlite")),
            toiler_server::trust::TrustStore::at(agent_dir.join("trust.json")),
        );
    routes::router(state)
}

async fn call(
    router: axum::Router,
    method: &str,
    uri: &str,
    body: Option<&str>,
    headers: &[(&str, &str)],
) -> Reply {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header("host", "127.0.0.1:30141");
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let request = match body {
        Some(text) => builder
            .header("content-type", "application/json")
            .body(Body::from(text.to_string())),
        None => builder.body(Body::empty()),
    }
    .unwrap();
    let response = router.oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    Reply {
        status,
        headers,
        body,
    }
}

async fn get(router: axum::Router, uri: &str) -> Reply {
    call(router, "GET", uri, None, &[]).await
}

/// 把绝对路径编码成前端 `encodeFilePathForApi` 的形状（去前导斜杠，逐段编码）。
fn encode_path(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    let prefix = if raw.starts_with("//") { "%2F%2F" } else { "" };
    let segments = raw
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(url_encode)
        .collect::<Vec<_>>()
        .join("/");
    format!("{prefix}{segments}")
}

fn url_encode(segment: &str) -> String {
    let mut out = String::new();
    for byte in segment.as_bytes() {
        let ch = *byte as char;
        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.' | '~') {
            out.push(ch);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

// ============================================================================
// 1) /api/files —— 六种 type
// ============================================================================

#[tokio::test]
async fn files_list_hides_ignored_names_and_marks_git_roots() {
    // 前端 FileExplorer 依赖：`entries[].isDir`、`gitRepository`、排序（目录优先）。
    let root = fixture_root("list");
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::create_dir_all(root.join("node_modules/pkg")).unwrap();
    std::fs::create_dir_all(root.join("app/.git")).unwrap();
    std::fs::write(root.join("README.md"), "# hi").unwrap();
    std::fs::write(root.join("main.pyc"), "x").unwrap();
    std::fs::write(root.join(".hidden"), "x").unwrap();

    let url = format!("/api/files/{}/", encode_path(&root));
    let reply = get(app(&root, &root), &url).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());

    let body = reply.json();
    let entries = body["entries"].as_array().unwrap();
    let names: Vec<&str> = entries.iter().filter_map(|e| e["name"].as_str()).collect();

    assert!(!names.contains(&"node_modules"), "忽略名单里的目录不出现");
    assert!(!names.contains(&"main.pyc"), "忽略后缀不出现");
    assert!(
        names.contains(&".hidden"),
        "点开头默认可见（hideDotDirs=false）"
    );
    assert!(names.contains(&"README.md"));

    // 目录优先，且 app 带 gitRepository
    assert_eq!(names.first(), Some(&"app"), "目录排在文件前");
    let app_entry = entries.iter().find(|e| e["name"] == "app").unwrap();
    assert_eq!(app_entry["isDir"], true);
    assert_eq!(app_entry["gitRepository"], true);
    let readme = entries.iter().find(|e| e["name"] == "README.md").unwrap();
    assert_eq!(readme["isDir"], false);
    assert!(readme.get("gitRepository").is_none());

    // list 不 stat 文件：size/modified 恒为 0 / ""
    assert_eq!(readme["size"], 0);
    assert_eq!(readme["modified"], "");

    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_git_repositories_finds_root_and_collapsed_subdirectories() {
    // AppShell 的 Ctrl/Cmd+G 依赖项目根、未展开的子仓库及用于区分同名目录的相对路径。
    let root = fixture_root("git-repositories");
    let project = root.join("workspace %");
    let nested = Path::new("packages").join("仓库");
    std::fs::create_dir_all(project.join(".git")).unwrap();
    std::fs::create_dir_all(project.join(&nested).join(".git")).unwrap();
    std::fs::create_dir_all(project.join("worktree")).unwrap();
    std::fs::write(project.join("worktree/.git"), "gitdir: elsewhere\n").unwrap();
    std::fs::create_dir_all(project.join("node_modules/ignored/.git")).unwrap();
    std::fs::create_dir_all(project.join("ordinary")).unwrap();
    let outside = root.join("outside");
    std::fs::create_dir_all(outside.join(".git")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&outside, project.join("linked")).unwrap();

    let router = app(&project, &project);
    let list_url = |path: &Path| format!("/api/files/{}?type=git-repositories", encode_path(path));
    let listing = get(router.clone(), &list_url(&project)).await;
    assert_eq!(listing.status, StatusCode::OK, "{}", listing.text());
    let simplified = |path: &Path| toiler_server::paths::simplified(&path.to_string_lossy());
    assert_eq!(
        listing.json(),
        json!({"repositories": [
            {"relativePath": ".", "path": simplified(&project)},
            {"relativePath": nested, "path": simplified(&project.join(&nested))},
            {"relativePath": "worktree", "path": simplified(&project.join("worktree"))},
        ], "truncated": false})
    );

    let one = get(router.clone(), &list_url(&project.join("packages"))).await;
    assert_eq!(one.status, StatusCode::OK, "{}", one.text());
    assert_eq!(one.json()["repositories"].as_array().unwrap().len(), 1);
    let none = get(router.clone(), &list_url(&project.join("ordinary"))).await;
    assert_eq!(none.status, StatusCode::OK, "{}", none.text());
    assert_eq!(none.json()["repositories"], json!([]));
    let denied = get(router, &list_url(&outside)).await;
    assert_eq!(denied.status, StatusCode::FORBIDDEN, "{}", denied.text());
    std::fs::remove_dir_all(root).unwrap();
}

#[tokio::test]
async fn files_list_and_read_project_paths_from_directory_picker() {
    // FileExplorer：项目可手动输入，也可选择 `/api/cwd/browse` 返回的 realpath。
    // Windows 下这两种形式分别覆盖普通盘符路径和 `\\?\` 扩展路径。
    let root = fixture_root("picker-files");
    let project = root.join("项目 100%20");
    let workspace = root.join("workspace");
    std::fs::create_dir_all(&workspace).unwrap();
    std::fs::create_dir_all(&project).unwrap();
    let name = "说明 %2E.txt";
    std::fs::write(project.join(name), "project contents").unwrap();
    let configs = root.join("configs");
    let router = app_with_agent_dir(&root.join("sessions"), &workspace, Some(&configs));
    let browse_url = format!(
        "/api/cwd/browse?path={}",
        url_encode(&project.to_string_lossy())
    );
    let browse = get(router.clone(), &browse_url).await;
    assert_eq!(browse.status, StatusCode::OK, "{}", browse.text());
    let browse_body = browse.json();
    let from_picker = browse_body["path"].as_str().unwrap();

    for selected in [project.as_path(), Path::new(from_picker)] {
        let payload = json!({ "cwd": selected }).to_string();
        let validated = call(
            router.clone(),
            "POST",
            "/api/cwd/validate",
            Some(&payload),
            &[],
        )
        .await;
        assert_eq!(validated.status, StatusCode::OK, "{}", validated.text());
        let validated = validated.json();
        let cwd = Path::new(validated["cwd"].as_str().unwrap());
        let url = format!("/api/files/{}?type=list", encode_path(cwd));
        let listed = get(router.clone(), &url).await;
        assert_eq!(listed.status, StatusCode::OK, "{url}: {}", listed.text());
        assert_eq!(listed.json()["entries"][0]["name"], name);

        let url = format!("/api/files/{}?type=read", encode_path(&cwd.join(name)));
        let file = get(router.clone(), &url).await;
        assert_eq!(file.status, StatusCode::OK, "{url}: {}", file.text());
        assert_eq!(file.json()["content"], "project contents");
    }
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_list_hides_dot_entries_when_asked() {
    // 前端只在项目根传 `hideDotDirs=true`。
    let root = fixture_root("dots");
    std::fs::write(root.join(".env"), "A=1").unwrap();
    std::fs::write(root.join("a.txt"), "x").unwrap();

    let url = format!(
        "/api/files/{}?type=list&hideDotDirs=true",
        encode_path(&root)
    );
    let body = get(app(&root, &root), &url).await.json();
    let names: Vec<&str> = body["entries"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|e| e["name"].as_str())
        .collect();
    assert_eq!(names, vec!["a.txt"]);
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_read_returns_text_json_with_language() {
    // 前端 FileViewer 用 `{content, language, size}` 选语法高亮与 Markdown 渲染。
    let root = fixture_root("readtext");
    std::fs::write(root.join("x.md"), "# 标题\n").unwrap();

    let url = format!("/api/files/{}?type=read", encode_path(&root.join("x.md")));
    let reply = get(app(&root, &root), &url).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(reply.header("content-type"), Some("application/json"));

    let body = reply.json();
    assert_eq!(body["content"], "# 标题\n");
    assert_eq!(body["language"], "markdown");
    assert_eq!(body["size"], 9); // "# 标题\n" = 2 + 3 + 1 + ... 按字节算
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_read_streams_images_as_bytes() {
    // Markdown 内嵌图直接 `<img src="/api/files/…?type=read">`，必须回原始字节。
    let root = fixture_root("readimg");
    // 最小合法 PNG（1×1 透明）
    let png: Vec<u8> = vec![
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00, 0x00, 0x00, 0x00, 0x49,
        0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];
    std::fs::write(root.join("p.png"), &png).unwrap();

    let url = format!("/api/files/{}?type=read", encode_path(&root.join("p.png")));
    let reply = get(app(&root, &root), &url).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.header("content-type"), Some("image/png"));
    assert_eq!(reply.body, png, "必须逐字节返回，不能被转成 base64 JSON");
    assert_eq!(reply.header("accept-ranges"), Some("bytes"));
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_read_supports_range_requests() {
    // 音视频拖动进度条、以及浏览器对 PDF 的分段读取。
    let root = fixture_root("range");
    // 用 `.m4a`（pi 的 AUDIO_EXT_TO_MIME 里有它）：`.mp4` 不在表里会被当文本读。
    std::fs::write(root.join("a.m4a"), vec![7u8; 1000]).unwrap();
    let url = format!("/api/files/{}?type=read", encode_path(&root.join("a.m4a")));

    let reply = call(
        app(&root, &root),
        "GET",
        &url,
        None,
        &[("range", "bytes=100-199")],
    )
    .await;
    assert_eq!(reply.status, StatusCode::PARTIAL_CONTENT);
    assert_eq!(reply.header("content-range"), Some("bytes 100-199/1000"));
    assert_eq!(reply.header("content-length"), Some("100"));
    assert_eq!(reply.body.len(), 100);

    // 越界 → 416 + `bytes */size`
    let bad = call(
        app(&root, &root),
        "GET",
        &url,
        None,
        &[("range", "bytes=5000-")],
    )
    .await;
    assert_eq!(bad.status, StatusCode::RANGE_NOT_SATISFIABLE);
    assert_eq!(bad.header("content-range"), Some("bytes */1000"));
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_read_rejects_oversized_text_previews() {
    // pi 的上限是 256KB，超过就 413（前端会显示「文件过大」）。
    let root = fixture_root("bigtext");
    std::fs::write(root.join("big.txt"), vec![b'a'; 300 * 1024]).unwrap();
    let url = format!(
        "/api/files/{}?type=read",
        encode_path(&root.join("big.txt"))
    );
    let reply = get(app(&root, &root), &url).await;
    assert_eq!(reply.status, StatusCode::PAYLOAD_TOO_LARGE);
    assert!(reply.text().contains("256KB"), "{}", reply.text());
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_meta_reports_the_fields_the_watcher_polls() {
    // FileViewer 的 watch 回调只读 `{size}`；DOCX 预览额外要 `previewKind`。
    let root = fixture_root("meta");
    std::fs::write(root.join("a.docx"), b"not really a docx").unwrap();
    let url = format!("/api/files/{}?type=meta", encode_path(&root.join("a.docx")));
    let body = get(app(&root, &root), &url).await.json();

    assert_eq!(body["size"], 17, "'not really a docx' 是 17 字节");
    assert_eq!(body["language"], "word");
    assert_eq!(body["previewKind"], "docx");
    assert_eq!(
        body["mime"],
        "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
    );
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_download_is_an_attachment_with_a_utf8_name() {
    let root = fixture_root("download");
    std::fs::write(root.join("计划.md"), "# x").unwrap();
    let url = format!(
        "/api/files/{}?type=download",
        encode_path(&root.join("计划.md"))
    );
    let reply = get(app(&root, &root), &url).await;
    assert_eq!(reply.status, StatusCode::OK);
    let disposition = reply.header("content-disposition").unwrap().to_string();
    assert!(disposition.starts_with("attachment;"), "{disposition}");
    assert!(
        disposition.contains("filename*=UTF-8''%E8%AE%A1%E5%88%92.md"),
        "{disposition}"
    );
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_preview_renders_docx_to_html() {
    // 前端把 `?type=preview` 塞进 iframe；非 docx 必须 400（它自己按扩展名分流）。
    let root = fixture_root("preview");
    write_minimal_docx(&root.join("doc.docx"));
    let url = format!(
        "/api/files/{}?type=preview",
        encode_path(&root.join("doc.docx"))
    );
    let reply = get(app(&root, &root), &url).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(
        reply.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    let html = reply.text();
    assert!(html.contains("<h1>标题一</h1>"), "{html}");
    assert!(html.contains("<strong>加粗</strong>"), "{html}");
    assert!(html.contains("<td>值</td>"), "{html}");
    // 与 pi 同一套 CSP：预览页不许跑脚本
    let csp = reply.header("content-security-policy").unwrap();
    assert!(csp.contains("default-src 'none'"), "{csp}");

    // 非 docx → 400
    std::fs::write(root.join("a.txt"), "x").unwrap();
    let other = format!(
        "/api/files/{}?type=preview",
        encode_path(&root.join("a.txt"))
    );
    assert_eq!(
        get(app(&root, &root), &other).await.status,
        StatusCode::BAD_REQUEST
    );
    std::fs::remove_dir_all(&root).ok();
}

/// 手搓一个最小 DOCX（标题 + 粗体 + 表格），避免测试依赖外部样本文件。
fn write_minimal_docx(path: &Path) {
    let document = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"><w:body>
<w:p><w:pPr><w:pStyle w:val="Heading1"/></w:pPr><w:r><w:t>标题一</w:t></w:r></w:p>
<w:p><w:r><w:rPr><w:b/></w:rPr><w:t>加粗</w:t></w:r></w:p>
<w:tbl><w:tr><w:tc><w:p><w:r><w:t>值</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
</w:body></w:document>"#;

    let mut buffer = Vec::new();
    {
        let mut zip = SimpleZip::new(&mut buffer);
        zip.add("word/document.xml", document.as_bytes());
    }
    std::fs::write(path, buffer).unwrap();
}

/// 极简 zip 写入器（stored，不压缩）：测试只需要「能被解析器读回来」。
struct SimpleZip<'a> {
    out: &'a mut Vec<u8>,
    entries: Vec<(String, u32, u32)>,
}

impl<'a> SimpleZip<'a> {
    fn new(out: &'a mut Vec<u8>) -> Self {
        Self {
            out,
            entries: Vec::new(),
        }
    }

    fn add(&mut self, name: &str, data: &[u8]) {
        let offset = self.out.len() as u32;
        // local file header（method 0 = stored，size 与 crc 留 0：解析器不用它们）
        self.out.extend_from_slice(&0x0403_4b50u32.to_le_bytes());
        self.out.extend_from_slice(&20u16.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes()); // method = stored
        self.out.extend_from_slice(&0u16.to_le_bytes()); // mtime
        self.out.extend_from_slice(&0u16.to_le_bytes()); // mdate
        self.out.extend_from_slice(&0u32.to_le_bytes()); // crc
        self.out
            .extend_from_slice(&(data.len() as u32).to_le_bytes());
        self.out
            .extend_from_slice(&(data.len() as u32).to_le_bytes());
        self.out
            .extend_from_slice(&(name.len() as u16).to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes());
        self.out.extend_from_slice(name.as_bytes());
        self.out.extend_from_slice(data);
        self.entries
            .push((name.to_string(), data.len() as u32, offset));
    }
}

impl Drop for SimpleZip<'_> {
    fn drop(&mut self) {
        let central_start = self.out.len() as u32;
        for (name, size, offset) in &self.entries {
            self.out.extend_from_slice(&0x0201_4b50u32.to_le_bytes());
            self.out.extend_from_slice(&20u16.to_le_bytes());
            self.out.extend_from_slice(&20u16.to_le_bytes());
            self.out.extend_from_slice(&0u16.to_le_bytes());
            self.out.extend_from_slice(&0u16.to_le_bytes()); // method = stored
            self.out.extend_from_slice(&0u16.to_le_bytes());
            self.out.extend_from_slice(&0u16.to_le_bytes());
            self.out.extend_from_slice(&0u32.to_le_bytes()); // crc
            self.out.extend_from_slice(&size.to_le_bytes());
            self.out.extend_from_slice(&size.to_le_bytes());
            self.out
                .extend_from_slice(&(name.len() as u16).to_le_bytes());
            self.out.extend_from_slice(&0u16.to_le_bytes()); // extra
            self.out.extend_from_slice(&0u16.to_le_bytes()); // comment
            self.out.extend_from_slice(&0u16.to_le_bytes()); // disk
            self.out.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
            self.out.extend_from_slice(&0u32.to_le_bytes()); // external attrs
            self.out.extend_from_slice(&offset.to_le_bytes());
            self.out.extend_from_slice(name.as_bytes());
        }
        let central_size = self.out.len() as u32 - central_start;
        self.out.extend_from_slice(&0x0605_4b50u32.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes()); // this disk
        self.out.extend_from_slice(&0u16.to_le_bytes()); // central disk
        self.out
            .extend_from_slice(&(self.entries.len() as u16).to_le_bytes());
        self.out
            .extend_from_slice(&(self.entries.len() as u16).to_le_bytes());
        self.out.extend_from_slice(&central_size.to_le_bytes());
        self.out.extend_from_slice(&central_start.to_le_bytes());
        self.out.extend_from_slice(&0u16.to_le_bytes()); // comment len
    }
}

#[tokio::test]
async fn files_watch_emits_named_sse_events() {
    // 前端 `es.addEventListener("connected" / "change")` —— 事件名错了就永远收不到。
    let root = fixture_root("watch");
    std::fs::write(root.join("a.txt"), "v1").unwrap();
    let url = format!("/api/files/{}?type=watch", encode_path(&root.join("a.txt")));

    let request = Request::builder()
        .uri(&url)
        .header("host", "127.0.0.1:30141")
        .body(Body::empty())
        .unwrap();
    let response = app(&root, &root).oneshot(request).await.unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(
        response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok()),
        Some("text/event-stream")
    );
    assert_eq!(
        response
            .headers()
            .get("cache-control")
            .and_then(|v| v.to_str().ok()),
        Some("no-cache, no-transform")
    );

    // 读第一帧：必须是 `connected`（前端收到它才去快照内容）
    use futures::StreamExt;
    let mut stream = response.into_body().into_data_stream();
    let first = tokio::time::timeout(std::time::Duration::from_secs(2), stream.next())
        .await
        .expect("应立刻收到 connected 帧")
        .expect("流不应空")
        .unwrap();
    let text = String::from_utf8_lossy(&first).to_string();
    assert!(text.contains("event: connected"), "{text:?}");
    assert!(text.contains("\"filePath\""), "{text:?}");
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_get_refuses_paths_outside_allowed_roots() {
    let root = fixture_root("deny");
    let allowed = root.join("allowed");
    std::fs::create_dir(&allowed).unwrap();
    let outside = root.join("outside.txt");
    std::fs::write(&outside, "outside").unwrap();
    let router = app_with_agent_dir(
        &root.join("sessions"),
        &allowed,
        Some(&root.join("configs")),
    );
    let url = format!("/api/files/{}?type=read", encode_path(&outside));
    let reply = get(router, &url).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(reply.json()["error"], "Access denied");
    std::fs::remove_dir_all(&root).ok();
}

#[cfg(unix)]
#[tokio::test]
async fn files_get_refuses_symlinks_outside_allowed_roots() {
    // 文件面板可以看到符号链接的名字，但打开时仍要检查 realpath。
    let root = fixture_root("deny-symlink");
    let allowed = root.join("allowed");
    std::fs::create_dir(&allowed).unwrap();
    let outside = root.join("outside.txt");
    std::fs::write(&outside, "outside").unwrap();
    let link = allowed.join("link.txt");
    std::os::unix::fs::symlink(&outside, &link).unwrap();
    let router = app_with_agent_dir(
        &root.join("sessions"),
        &allowed,
        Some(&root.join("configs")),
    );
    let url = format!("/api/files/{}?type=read", encode_path(&link));
    let reply = get(router, &url).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_get_rejects_unknown_types_and_dotdot_escapes() {
    let root = fixture_root("badtype");
    std::fs::write(root.join("a.txt"), "x").unwrap();

    let bad = format!("/api/files/{}?type=diff", encode_path(&root.join("a.txt")));
    assert_eq!(
        get(app(&root, &root), &bad).await.status,
        StatusCode::BAD_REQUEST
    );

    for parent in ["..", "%2E%2E"] {
        let escape = format!("/api/files/{}/{parent}/etc/hosts", encode_path(&root));
        assert_eq!(
            get(app(&root, &root), &escape).await.status,
            StatusCode::BAD_REQUEST
        );
    }
    std::fs::remove_dir_all(&root).ok();
}

// ============================================================================
// 2) /api/files 写侧
// ============================================================================

#[tokio::test]
async fn files_put_saves_content_and_reports_size() {
    // FileViewer 的保存：`PUT ?type=read` + `{content, allowEmpty}` → `{size}`。
    let root = fixture_root("write");
    std::fs::write(root.join("a.txt"), "old").unwrap();
    let url = format!("/api/files/{}?type=read", encode_path(&root.join("a.txt")));

    let reply = call(
        app(&root, &root),
        "PUT",
        &url,
        Some(r#"{"content":"new content"}"#),
        &[],
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(reply.json()["size"], 11);
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        "new content"
    );
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_put_blocks_accidental_empty_overwrites() {
    let root = fixture_root("writeempty");
    std::fs::write(root.join("a.txt"), "old").unwrap();
    let url = format!("/api/files/{}?type=read", encode_path(&root.join("a.txt")));

    let blocked = call(
        app(&root, &root),
        "PUT",
        &url,
        Some(r#"{"content":""}"#),
        &[],
    )
    .await;
    assert_eq!(blocked.status, StatusCode::CONFLICT);
    let body = blocked.json();
    assert_eq!(body["code"], "empty_overwrite_blocked");
    assert_eq!(
        std::fs::read_to_string(root.join("a.txt")).unwrap(),
        "old",
        "被拦住时不能动文件"
    );

    // 显式允许后放行
    let allowed = call(
        app(&root, &root),
        "PUT",
        &url,
        Some(r#"{"content":"","allowEmpty":true}"#),
        &[],
    )
    .await;
    assert_eq!(allowed.status, StatusCode::OK);
    assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "");
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_put_rejects_oversized_and_non_string_content() {
    let root = fixture_root("writebig");
    std::fs::write(root.join("a.txt"), "old").unwrap();
    let url = format!("/api/files/{}?type=read", encode_path(&root.join("a.txt")));

    let no_content = call(
        app(&root, &root),
        "PUT",
        &url,
        Some(r#"{"content":1}"#),
        &[],
    )
    .await;
    assert_eq!(no_content.status, StatusCode::BAD_REQUEST);

    let huge = format!(r#"{{"content":"{}"}}"#, "a".repeat(300 * 1024));
    let too_big = call(app(&root, &root), "PUT", &url, Some(&huge), &[]).await;
    assert_eq!(too_big.status, StatusCode::PAYLOAD_TOO_LARGE);
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_patch_renames_and_refuses_occupied_destinations() {
    // FileExplorer 的重命名：`PATCH {name}` → `{path, name}`；撞名 409 already_exists。
    let root = fixture_root("rename");
    std::fs::write(root.join("a.txt"), "x").unwrap();
    std::fs::write(root.join("b.txt"), "y").unwrap();
    let url = format!("/api/files/{}", encode_path(&root.join("a.txt")));

    let ok = call(
        app(&root, &root),
        "PATCH",
        &url,
        Some(r#"{"name":"c.txt"}"#),
        &[],
    )
    .await;
    assert_eq!(ok.status, StatusCode::OK, "{}", ok.text());
    let body = ok.json();
    assert_eq!(body["name"], "c.txt");
    assert!(body["path"].as_str().unwrap().ends_with("c.txt"));
    assert!(root.join("c.txt").exists() && !root.join("a.txt").exists());

    let conflict = call(
        app(&root, &root),
        "PATCH",
        &format!("/api/files/{}", encode_path(&root.join("c.txt"))),
        Some(r#"{"name":"b.txt"}"#),
        &[],
    )
    .await;
    assert_eq!(conflict.status, StatusCode::CONFLICT);
    assert_eq!(conflict.json()["code"], "already_exists");
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_patch_rejects_names_that_contain_paths() {
    let root = fixture_root("renamebad");
    std::fs::write(root.join("a.txt"), "x").unwrap();
    let url = format!("/api/files/{}", encode_path(&root.join("a.txt")));
    for name in ["../x.txt", "sub/x.txt", ".", "..", ""] {
        let body = format!(r#"{{"name":"{name}"}}"#);
        let reply = call(app(&root, &root), "PATCH", &url, Some(&body), &[]).await;
        assert_eq!(reply.status, StatusCode::BAD_REQUEST, "name={name:?}");
        assert_eq!(reply.json()["code"], "invalid_name", "name={name:?}");
    }
    assert!(root.join("a.txt").exists());
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_upload_check_reports_conflicts_and_non_replaceable() {
    // 拖拽上传前先查一遍：`POST {fileNames}` → `{conflicts, nonReplaceable}`。
    let root = fixture_root("upcheck");
    std::fs::write(root.join("exists.txt"), "x").unwrap();
    std::fs::create_dir_all(root.join("adir")).unwrap();
    let url = format!("/api/files/{}?type=upload-check", encode_path(&root));

    // GET 带 upload-check 时由 type 校验先挡下（upload 系列只接受 POST 语义）
    let via_get = get(app(&root, &root), &url).await;
    assert_eq!(
        via_get.status,
        StatusCode::BAD_REQUEST,
        "{}",
        via_get.text()
    );

    let reply = call(
        app(&root, &root),
        "POST",
        &url,
        Some(r#"{"fileNames":["exists.txt","adir","new.txt"]}"#),
        &[],
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    assert_eq!(body["conflicts"], json!(["exists.txt", "adir"]));
    assert_eq!(
        body["nonReplaceable"],
        json!(["adir"]),
        "目录不能被上传覆盖"
    );
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_upload_check_validates_names() {
    let root = fixture_root("upcheckbad");
    let url = format!("/api/files/{}?type=upload-check", encode_path(&root));

    let empty = call(
        app(&root, &root),
        "POST",
        &url,
        Some(r#"{"fileNames":[]}"#),
        &[],
    )
    .await;
    assert_eq!(empty.status, StatusCode::BAD_REQUEST);
    assert!(
        empty.text().contains("No files selected"),
        "{}",
        empty.text()
    );

    let traversal = call(
        app(&root, &root),
        "POST",
        &url,
        Some(r#"{"fileNames":["../evil.txt"]}"#),
        &[],
    )
    .await;
    assert_eq!(traversal.status, StatusCode::BAD_REQUEST);
    assert!(
        traversal.text().contains("must not contain a path"),
        "{}",
        traversal.text()
    );
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_upload_writes_multipart_files() {
    let root = fixture_root("upload");
    let url = format!(
        "/api/files/{}?type=upload&conflict=error",
        encode_path(&root)
    );
    let reply = post_multipart(
        app(&root, &root),
        &url,
        &[
            ("files", "one.txt", b"first"),
            ("files", "two.txt", b"second"),
        ],
    )
    .await;

    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    assert_eq!(body["uploaded"], json!(["one.txt", "two.txt"]));
    assert_eq!(body["skipped"], json!([]));
    assert_eq!(body["errors"], json!([]));
    assert_eq!(
        std::fs::read_to_string(root.join("one.txt")).unwrap(),
        "first"
    );
    assert_eq!(
        std::fs::read_to_string(root.join("two.txt")).unwrap(),
        "second"
    );
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn files_upload_honours_the_conflict_strategy() {
    let root = fixture_root("uploadconflict");
    std::fs::write(root.join("a.txt"), "old").unwrap();

    // error：整体 409，且不动已有文件
    let url = format!(
        "/api/files/{}?type=upload&conflict=error",
        encode_path(&root)
    );
    let blocked = post_multipart(app(&root, &root), &url, &[("files", "a.txt", b"new")]).await;
    assert_eq!(blocked.status, StatusCode::CONFLICT);
    assert_eq!(blocked.json()["conflicts"], json!(["a.txt"]));
    assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "old");

    // skip：跳过，返回 skipped
    let url = format!(
        "/api/files/{}?type=upload&conflict=skip",
        encode_path(&root)
    );
    let skipped = post_multipart(app(&root, &root), &url, &[("files", "a.txt", b"new")]).await;
    assert_eq!(skipped.status, StatusCode::OK);
    assert_eq!(skipped.json()["skipped"], json!(["a.txt"]));
    assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "old");

    // overwrite：覆盖
    let url = format!(
        "/api/files/{}?type=upload&conflict=overwrite",
        encode_path(&root)
    );
    let replaced = post_multipart(app(&root, &root), &url, &[("files", "a.txt", b"new")]).await;
    assert_eq!(replaced.status, StatusCode::OK);
    assert_eq!(std::fs::read_to_string(root.join("a.txt")).unwrap(), "new");

    // 非法策略
    let url = format!(
        "/api/files/{}?type=upload&conflict=bogus",
        encode_path(&root)
    );
    let bad = post_multipart(app(&root, &root), &url, &[("files", "z.txt", b"x")]).await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST);
    std::fs::remove_dir_all(&root).ok();
}

fn multipart_body(files: &[(&str, &str, &[u8])]) -> (String, Vec<u8>) {
    const BOUNDARY: &str = "XyZzY123";
    let mut out: Vec<u8> = Vec::new();
    for (field, name, data) in files {
        out.extend_from_slice(format!("--{BOUNDARY}\r\n").as_bytes());
        out.extend_from_slice(
            format!(
                "Content-Disposition: form-data; name=\"{field}\"; filename=\"{name}\"\r\n\
                 Content-Type: application/octet-stream\r\n\r\n"
            )
            .as_bytes(),
        );
        out.extend_from_slice(data);
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(format!("--{BOUNDARY}--\r\n").as_bytes());
    (BOUNDARY.to_string(), out)
}

async fn post_multipart(router: axum::Router, uri: &str, files: &[(&str, &str, &[u8])]) -> Reply {
    let (boundary, body) = multipart_body(files);
    let request = Request::builder()
        .method("POST")
        .uri(uri)
        .header("host", "127.0.0.1:30141")
        .header(
            "content-type",
            format!("multipart/form-data; boundary={boundary}"),
        )
        .body(Body::from(body))
        .unwrap();
    let response = router.oneshot(request).await.unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = response
        .into_body()
        .collect()
        .await
        .unwrap()
        .to_bytes()
        .to_vec();
    Reply {
        status,
        headers,
        body,
    }
}

// ============================================================================
// 3) 会话
// ============================================================================

const SESSION_HEADER: &str = r#"{"type":"session","version":3,"id":"sess-a","timestamp":"2026-11-10T06:41:44.431Z","cwd":"/tmp/demo"}"#;

fn write_session(root: &Path, entries: &[&str]) -> PathBuf {
    let dir = root.join("--tmp-demo--");
    std::fs::create_dir_all(&dir).unwrap();
    let mut text = String::from(SESSION_HEADER);
    text.push('\n');
    for entry in entries {
        text.push_str(entry);
        text.push('\n');
    }
    let path = dir.join("2026-11-10T06-41-44-431Z_sess-a.jsonl");
    std::fs::write(&path, text).unwrap();
    path
}

#[tokio::test]
async fn sessions_list_exposes_every_field_the_sidebar_reads() {
    // SessionSidebar 读：name / cwd / modified / messageCount / firstMessage /
    // projectRoot / projectKey / parentSessionId。
    let root = fixture_root("sesslist");
    write_session(
        &root,
        &[
            r#"{"type":"message","id":"m1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"第一个问题"}],"timestamp":1794292905000}}"#,
            r#"{"type":"session_info","id":"m2","parentId":"m1","timestamp":"2026-11-10T06:41:46.000Z","name":"缓存讨论"}"#,
        ],
    );

    let body = get(app(&root, Path::new("/tmp/demo")), "/api/sessions")
        .await
        .json();
    let sessions = body["sessions"].as_array().unwrap();
    assert_eq!(sessions.len(), 1);
    let item = &sessions[0];
    for field in [
        "path",
        "id",
        "cwd",
        "name",
        "created",
        "modified",
        "messageCount",
        "firstMessage",
        "parentSessionId",
        "transient",
        "projectRoot",
        "projectKey",
    ] {
        assert!(item.get(field).is_some(), "缺少字段 {field}：{item}");
    }
    assert_eq!(item["id"], "sess-a");
    assert_eq!(item["name"], "缓存讨论");
    assert_eq!(item["firstMessage"], "第一个问题");
    assert!(
        body.get("sessionsUpdatedAt").is_some(),
        "客户端用它判新鲜度"
    );
    std::fs::remove_dir_all(&root).ok();
}

/// 侧栏与搜索隐藏旧版本留下的草稿，但按 id 仍能打开，且不改写旧文件。
#[tokio::test]
async fn history_hides_unnamed_empty_drafts_without_deleting_them() {
    let root = fixture_root("hidden-draft");
    let path = write_session(
        &root,
        &[
            r#"{"type":"thinking_level_change","id":"t1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","thinkingLevel":"high"}"#,
        ],
    );
    let original = std::fs::read(&path).unwrap();
    let stores = fixture_root("hidden-draft-stores");
    let router = app_with_agent_dir(&root, &root, Some(&stores));
    let listed = get(router.clone(), "/api/sessions?force=1").await.json();
    assert_eq!(listed["sessions"], json!([]));
    let searched = get(router.clone(), "/api/sessions/search?q=demo")
        .await
        .json();
    assert_eq!(searched["matches"], json!([]));
    assert_eq!(
        get(router.clone(), "/api/mobile/state").await.json()["sessionId"],
        Value::Null
    );
    let detail = get(router.clone(), "/api/sessions/sess-a").await.json();
    assert_eq!(detail["info"]["messageCount"], 0);
    assert_eq!(std::fs::read(&path).unwrap(), original);

    let renamed = call(
        router.clone(),
        "PATCH",
        "/api/sessions/sess-a",
        Some(r#"{"name":"特意保留"}"#),
        &[],
    )
    .await;
    assert_eq!(renamed.status, StatusCode::OK);
    assert_eq!(
        get(router, "/api/sessions").await.json()["sessions"][0]["name"],
        "特意保留"
    );
    assert!(std::fs::read(&path).unwrap().starts_with(&original));
    std::fs::remove_dir_all(root).unwrap();
    std::fs::remove_dir_all(stores).unwrap();
}

#[tokio::test]
async fn sessions_detail_carries_tree_context_and_paging() {
    let root = fixture_root("sessdetail");
    let mut entries: Vec<String> = Vec::new();
    for index in 0..5 {
        entries.push(format!(
            r#"{{"type":"message","id":"m{index}","parentId":{},"timestamp":"2026-11-10T06:41:4{index}.000Z","message":{{"role":"user","content":[{{"type":"text","text":"消息 {index}"}}],"timestamp":179429290{index}000}}}}"#,
            if index == 0 {
                "null".to_string()
            } else {
                format!("\"m{}\"", index - 1)
            }
        ));
    }
    let refs: Vec<&str> = entries.iter().map(String::as_str).collect();
    write_session(&root, &refs);

    let body = get(app(&root, Path::new("/tmp/demo")), "/api/sessions/sess-a")
        .await
        .json();
    assert_eq!(body["sessionId"], "sess-a");
    assert!(body["filePath"].as_str().unwrap().ends_with("sess-a.jsonl"));
    assert!(body["info"].is_object());
    assert!(body["leafId"].is_string());
    assert!(body["tree"].is_array());
    assert!(body["context"]["messages"].is_array());
    assert!(body["paging"]["totalMessages"].is_number());
    assert!(body["totalActiveMs"].is_number());

    // limit 夹在 1..400
    let small = get(
        app(&root, Path::new("/tmp/demo")),
        "/api/sessions/sess-a?limit=2",
    )
    .await
    .json();
    let messages = small["context"]["messages"].as_array().unwrap();
    assert!(
        messages.len() <= 2,
        "limit=2 时不该回 {} 条",
        messages.len()
    );
    std::fs::remove_dir_all(&root).ok();
}

/// 「设置里选的默认模型」必须真的生效。
///
/// 阶段 5 续聊走查发现：`LiveAgent::start` 只用了 `catalog.default_model()`
/// （models.json 里第一个可用项），`AppState::default_model_ref()`（读 settings.json）
/// 从没被用上 —— 用户在设置里选的默认模型完全不生效，续聊会用错模型。
#[tokio::test]
async fn default_model_ref_prefers_settings_over_catalog() {
    let root = fixture_root("defmodel");
    // 一个只有两个模型的最小 models.json
    let models = json!({
        "providers": {
            "first": {
                "api": "openai-completions",
                "baseUrl": "https://first.example.test/v1",
                "models": [{"id": "model-a"}]
            },
            "second": {
                "api": "openai-completions",
                "baseUrl": "https://second.example.test/v1",
                "models": [{"id": "model-b"}]
            }
        }
    });
    let catalog = ModelCatalog::from_config(models, None).unwrap();
    // 空 settings：`SettingsFile::default()` 会读用户真实的 `settings.json`，
    // 那样这个用例的结果就取决于本机配置（违背「测试不碰真实数据目录」）。
    let settings_path = root.join("settings.json");
    let state = AppState::with_cwd(&root, catalog, &root).with_stores(
        toiler_server::auth::AuthStore::default(),
        toiler_server::models_json::ModelsFile::default(),
        toiler_server::settings::SettingsFile::at(&settings_path),
        toiler_server::projects::ProjectStore::default(),
        toiler_server::trust::TrustStore::default(),
    );
    // 不设 settings 时退回 catalog 默认（first/model-a）
    assert_eq!(
        state.default_model_ref(),
        Some(("first".to_string(), "model-a".to_string()))
    );

    // settings.json 指向 second/model-b → 必须跟着变
    std::fs::write(
        &settings_path,
        r#"{"defaultProvider":"second","defaultModel":"model-b"}"#,
    )
    .unwrap();
    let state = AppState::with_cwd(&root, ModelCatalog::from_config(json!({
        "providers": {
            "first": {"api": "openai-completions", "baseUrl": "https://first.example.test/v1", "models": [{"id": "model-a"}]},
            "second": {"api": "openai-completions", "baseUrl": "https://second.example.test/v1", "models": [{"id": "model-b"}]}
        }
    }), None).unwrap(), &root)
    .with_stores(
        toiler_server::auth::AuthStore::default(),
        toiler_server::models_json::ModelsFile::default(),
        toiler_server::settings::SettingsFile::at(&settings_path),
        toiler_server::projects::ProjectStore::default(),
        toiler_server::trust::TrustStore::default(),
    );
    assert_eq!(
        state.default_model_ref(),
        Some(("second".to_string(), "model-b".to_string())),
        "settings.json 里的默认模型必须优先于 catalog 的第一个可用项"
    );

    // settings 指向不存在的模型 → 安全退回 catalog 默认
    std::fs::write(
        &settings_path,
        r#"{"defaultProvider":"ghost","defaultModel":"missing"}"#,
    )
    .unwrap();
    let state = AppState::with_cwd(&root, ModelCatalog::from_config(json!({
        "providers": {"first": {"api": "openai-completions", "baseUrl": "https://first.example.test/v1", "models": [{"id": "model-a"}]}}
    }), None).unwrap(), &root)
    .with_stores(
        toiler_server::auth::AuthStore::default(),
        toiler_server::models_json::ModelsFile::default(),
        toiler_server::settings::SettingsFile::at(&settings_path),
        toiler_server::projects::ProjectStore::default(),
        toiler_server::trust::TrustStore::default(),
    );
    assert_eq!(
        state.default_model_ref(),
        Some(("first".to_string(), "model-a".to_string()))
    );
    std::fs::remove_dir_all(&root).ok();
}

/// `with_binding` 必须能在 state 已被 clone 之后调用。
///
/// 阶段 5 真机启动抓到的崩溃：桌面壳先 `state.clone()` 预热会话列表，再
/// `with_binding(...)`，早先用 `Arc::get_mut().expect()` 直接 panic，
/// 应用一启动就 Abort trap。
#[tokio::test]
async fn binding_can_be_set_after_the_state_was_cloned() {
    let root = fixture_root("binding");
    let catalog = ModelCatalog::from_config(json!({ "providers": {} }), None).unwrap();
    let state = AppState::with_cwd(&root, catalog, &root);

    let clone = state.clone(); // 模拟预热任务持有的一份
    let bound = state.with_binding("0.0.0.0", 12345);

    assert_eq!(bound.server_port(), 12345);
    assert_eq!(bound.bind_host(), "0.0.0.0");
    // 共享槽：已经存在的克隆也能看到新值（这正是修复的意义）
    assert_eq!(clone.server_port(), 12345);
    std::fs::remove_dir_all(&root).ok();
}

/// 阶段 5 走查抓到的真实白屏回归：v3 里的 toolCall 块是 `{id, name, arguments}`，
/// 而前端读 `{toolCallId, toolName, input}`。不归一化时 `toolName` 是 undefined，
/// 前端 `isFileWritingToolName(undefined)` 直接 TypeError —— 打开**任何带工具调用**
/// 的历史会话都会整页白屏。
#[tokio::test]
async fn sessions_context_normalizes_tool_call_blocks_for_the_ui() {
    let root = fixture_root("toolnormalize");
    write_session(
        &root,
        &[
            r#"{"type":"message","id":"m1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"跑个命令"}],"timestamp":1794292905000}}"#,
            r#"{"type":"message","id":"m2","parentId":"m1","timestamp":"2026-11-10T06:41:46.000Z","message":{"role":"assistant","content":[{"type":"toolCall","id":"call_1","name":"bash","arguments":{"command":"echo hi"}}],"api":"openai-responses","provider":"qoder","model":"DeepSeek-Flash","usage":{"input":1,"output":1,"cacheRead":0,"cacheWrite":0,"reasoning":0,"totalTokens":2,"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}},"stopReason":"toolUse","timestamp":1794292906000}}"#,
            r#"{"type":"message","id":"m3","parentId":"m2","timestamp":"2026-11-10T06:41:47.000Z","message":{"role":"toolResult","toolCallId":"call_1","toolName":"bash","content":[{"type":"text","text":"hi"}]}}"#,
        ],
    );

    let body = get(app(&root, Path::new("/tmp/demo")), "/api/sessions/sess-a")
        .await
        .json();
    let messages = body["context"]["messages"].as_array().unwrap();
    let assistant = messages
        .iter()
        .find(|m| m["role"] == "assistant")
        .expect("assistant 消息应在 context 里");
    let block = &assistant["content"][0];
    assert_eq!(block["type"], "toolCall");
    assert_eq!(block["toolCallId"], "call_1", "前端读 toolCallId：{block}");
    assert_eq!(block["toolName"], "bash", "前端读 toolName：{block}");
    assert_eq!(
        block["input"]["command"], "echo hi",
        "前端读 input：{block}"
    );

    // toolResult 本来就是 toolName，不该被改名
    let result = messages
        .iter()
        .find(|m| m["role"] == "toolResult")
        .expect("toolResult 应在 context 里");
    assert_eq!(result["toolName"], "bash");
    assert_eq!(result["toolCallId"], "call_1");
    std::fs::remove_dir_all(&root).ok();
}

/// 同一处回归的另一半：`role: "system"` 的转录消息（prompt / 工具清单）不进 context。
#[tokio::test]
async fn sessions_context_skips_system_messages() {
    let root = fixture_root("sysmsgs");
    write_session(
        &root,
        &[
            r#"{"type":"message","id":"m0","parentId":null,"timestamp":"2026-11-10T06:41:44.000Z","message":{"role":"system","content":[{"type":"text","text":"you are pi"}],"timestamp":1794292904000}}"#,
            r#"{"type":"message","id":"m1","parentId":"m0","timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"hi"}],"timestamp":1794292905000}}"#,
        ],
    );
    let body = get(app(&root, Path::new("/tmp/demo")), "/api/sessions/sess-a")
        .await
        .json();
    let messages = body["context"]["messages"].as_array().unwrap();
    assert!(
        messages.iter().all(|m| m["role"] != "system"),
        "system 消息不该出现在 context 里：{messages:?}"
    );
    assert_eq!(messages.len(), 1);
    std::fs::remove_dir_all(&root).ok();
}

/// `deferThinking` 要把思考正文清空并标记 `deferred`（前端据此显示「展开思考」）。
#[tokio::test]
async fn sessions_defer_thinking_clears_and_marks_blocks() {
    let root = fixture_root("deferthinking");
    write_session(
        &root,
        &[
            r#"{"type":"message","id":"m1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"想一下"}],"timestamp":1794292905000}}"#,
            r#"{"type":"message","id":"m2","parentId":"m1","timestamp":"2026-11-10T06:41:46.000Z","message":{"role":"assistant","content":[{"type":"thinking","thinking":"很长的推理"},{"type":"text","text":"答案"}],"api":"openai-responses","provider":"qoder","model":"x","usage":{"input":1,"output":1,"cacheRead":0,"cacheWrite":0,"reasoning":0,"totalTokens":2,"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}},"stopReason":"stop","timestamp":1794292906000}}"#,
        ],
    );

    let plain = get(app(&root, Path::new("/tmp/demo")), "/api/sessions/sess-a")
        .await
        .json();
    let assistant = plain["context"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "assistant")
        .unwrap()
        .clone();
    assert_eq!(
        assistant["content"][0]["thinking"], "很长的推理",
        "默认不裁剪"
    );
    assert!(assistant["content"][0].get("deferred").is_none());

    let deferred = get(
        app(&root, Path::new("/tmp/demo")),
        "/api/sessions/sess-a?deferThinking=1",
    )
    .await
    .json();
    let assistant = deferred["context"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["role"] == "assistant")
        .unwrap()
        .clone();
    assert_eq!(assistant["content"][0]["thinking"], "");
    assert_eq!(assistant["content"][0]["deferred"], true);
    assert_eq!(assistant["content"][1]["text"], "答案", "正文不受影响");
    std::fs::remove_dir_all(&root).ok();
}

/// `deferMedia` 只占位 **toolResult** 里的图。
///
/// 前端首屏一直带 `deferMedia=1`（`useAgentSession.ts` 的 `loadSession`）。
/// 早期实现不分 role 一律换掉，于是重开有图的历史会话时，用户提问里亲手附的图
/// 永久变成一行 `[image: …]` —— 而图片没有像 thinking 那样的回捞接口
/// （`entries/{id}/thinking`），占位后就真的取不回来了。
#[tokio::test]
async fn sessions_defer_media_keeps_user_images_but_trims_tool_results() {
    let root = fixture_root("defermedia");
    let user_image = format!(
        r##"{{"type":"image","source":{{"type":"base64","media_type":"image/png","data":"{}"}}}}"##,
        "A".repeat(4096)
    );
    let tool_image = format!(
        r##"{{"type":"image","data":"{}","mimeType":"image/jpeg"}}"##,
        "B".repeat(4096)
    );
    let user_entry = format!(
        r#"{{"type":"message","id":"m1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{{"role":"user","content":[{{"type":"text","text":"看这两张图"}},{user_image}],"timestamp":1794292905000}}}}"#
    );
    let tool_entry = format!(
        r#"{{"type":"message","id":"m2","parentId":"m1","timestamp":"2026-11-10T06:41:46.000Z","message":{{"role":"toolResult","toolCallId":"t1","toolName":"read","content":[{{"type":"text","text":"附件图"}},{tool_image}],"isError":false,"timestamp":1794292906000}}}}"#
    );
    write_session(&root, &[&user_entry, &tool_entry]);

    let body = get(
        app(&root, Path::new("/tmp/demo")),
        "/api/sessions/sess-a?deferMedia=1",
    )
    .await
    .json();
    let messages = body["context"]["messages"].as_array().unwrap();

    let user = messages.iter().find(|m| m["role"] == "user").unwrap();
    assert_eq!(
        user["content"][1]["type"], "image",
        "用户提问里的图必须保留：{user}"
    );
    assert_eq!(user["content"][1]["source"]["media_type"], "image/png");

    let tool = messages.iter().find(|m| m["role"] == "toolResult").unwrap();
    assert_eq!(tool["content"][1]["type"], "text", "{tool}");
    let placeholder = tool["content"][1]["text"].as_str().unwrap();
    assert!(
        placeholder.starts_with("[image: image/jpeg"),
        "{placeholder}"
    );
    assert!(!tool.to_string().contains("BBBB"), "工具图正文不能被带出来");

    std::fs::remove_dir_all(&root).ok();
}

/// 翻页（`/context?before=…`）与首屏必须用同一套投影：
/// 前端 `loadEarlierMessages` 也带这两个参数，否则同一屏里「首屏的图是占位、
/// 翻上去的图是完整 base64」。
#[tokio::test]
async fn sessions_context_honours_defer_params_when_paging() {
    let root = fixture_root("deferpaging");
    let tool_image = format!(
        r##"{{"type":"image","data":"{}","mimeType":"image/png"}}"##,
        "C".repeat(4096)
    );
    let entries: Vec<String> = (0..4)
        .map(|i| {
            if i == 0 {
                format!(
                    r#"{{"type":"message","id":"m0","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{{"role":"toolResult","toolCallId":"t0","toolName":"read","content":[{tool_image}],"isError":false,"timestamp":1794292905000}}}}"#
                )
            } else {
                format!(
                    r#"{{"type":"message","id":"m{i}","parentId":"m{prev}","timestamp":"2026-11-10T06:41:4{i}.000Z","message":{{"role":"user","content":[{{"type":"text","text":"第 {i} 条"}}],"timestamp":1794292905000}}}}"#,
                    prev = i - 1
                )
            }
        })
        .collect();
    let refs: Vec<&str> = entries.iter().map(String::as_str).collect();
    write_session(&root, &refs);

    let body = get(
        app(&root, Path::new("/tmp/demo")),
        "/api/sessions/sess-a/context?before=m1&limit=2&deferThinking=1&deferMedia=1",
    )
    .await
    .json();
    let messages = body["context"]["messages"].as_array().unwrap();
    let tool = messages
        .iter()
        .find(|m| m["role"] == "toolResult")
        .unwrap_or_else(|| panic!("没拿到翻页里的 toolResult：{body}"));
    assert_eq!(tool["content"][0]["type"], "text", "{tool}");
    assert!(
        tool["content"][0]["text"]
            .as_str()
            .unwrap()
            .starts_with("[image: image/png"),
        "{tool}"
    );
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn sessions_rename_appends_a_session_info_entry() {
    // PATCH 改名走的是「追加 session_info」而不是改 header（pi 的做法）。
    let root = fixture_root("sessrename");
    let path = write_session(
        &root,
        &[
            r#"{"type":"message","id":"m1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"hi"}],"timestamp":1794292905000}}"#,
        ],
    );
    let before = std::fs::read_to_string(&path).unwrap();

    let reply = call(
        app(&root, Path::new("/tmp/demo")),
        "PATCH",
        "/api/sessions/sess-a",
        Some(r#"{"name":"新名字"}"#),
        &[],
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());

    let after = std::fs::read_to_string(&path).unwrap();
    assert!(
        after.starts_with(&before),
        "必须 append-only，老字节一字不改"
    );
    assert!(after.contains("session_info"), "{after}");
    assert!(after.contains("新名字"));

    let detail = get(app(&root, Path::new("/tmp/demo")), "/api/sessions/sess-a")
        .await
        .json();
    assert_eq!(detail["info"]["name"], "新名字");
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn sessions_search_finds_text_in_bodies() {
    let root = fixture_root("sesssearch");
    write_session(
        &root,
        &[
            r#"{"type":"message","id":"m1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"用 Redis 做缓存"}],"timestamp":1794292905000}}"#,
        ],
    );
    let body = get(
        app(&root, Path::new("/tmp/demo")),
        "/api/sessions/search?q=Redis",
    )
    .await
    .json();
    let results = body["matches"].as_array().unwrap();
    assert_eq!(results.len(), 1, "{body}");
    assert_eq!(results[0]["sessionId"], "sess-a");
    assert!(results[0]["snippet"].as_str().unwrap().contains("Redis"));
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn sessions_delete_removes_the_file() {
    let root = fixture_root("sessdelete");
    let path = write_session(
        &root,
        &[
            r#"{"type":"message","id":"m1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"hi"}],"timestamp":1794292905000}}"#,
        ],
    );
    let reply = call(
        app(&root, Path::new("/tmp/demo")),
        "DELETE",
        "/api/sessions/sess-a",
        None,
        &[],
    )
    .await;
    assert!(reply.status.is_success(), "{}", reply.text());
    assert!(!path.exists());
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn sessions_export_page_carries_a_visible_way_back() {
    // 前端 `AppShell.handleViewFullHistory` 依赖：
    // - 桌面壳里 `window.open` 不建子窗口，导出页是**整页导航**进来的（`?desktop=1`），
    //   页面上没有浏览器后退键，所以必须自带一个可见的返回按钮。
    // - 浏览器里走 `?inline=1` 新标签页，同样需要那个按钮（否则用户只能手动关标签）。
    // - 下载形态（attachment）不该带任何界面元素。
    let root = fixture_root("sessexport");
    write_session(
        &root,
        &[
            r#"{"type":"message","id":"m1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"导出测试"}],"timestamp":1794292905000}}"#,
        ],
    );
    let router = app(&root, Path::new("/tmp/demo"));
    let back_id = "toiler-export-back";

    // 1) 桌面壳：带白名单内 returnTo，按钮直接回跳那个地址（界面语言中文）。
    let return_to = "http://127.0.0.1:30141/?session=sess-a";
    let desktop = get(
        router.clone(),
        &format!(
            "/api/sessions/sess-a/export?inline=1&desktop=1&lang=zh-CN&returnTo={}",
            url_encode(return_to)
        ),
    )
    .await;
    assert_eq!(desktop.status, StatusCode::OK, "{}", desktop.text());
    assert!(
        desktop
            .header("content-disposition")
            .unwrap_or_default()
            .starts_with("inline"),
        "页面形态必须是 inline：{:?}",
        desktop.header("content-disposition")
    );
    let html = desktop.text();
    assert!(html.contains(back_id), "导出页没有返回按钮：{html}");
    assert!(
        html.contains("返回对话"),
        "返回按钮文案应跟界面语言：{html}"
    );
    assert!(html.contains("<html lang=\"zh-CN\">"), "{html}");
    assert!(
        html.contains(&format!("location.replace({})", json!(return_to))),
        "返回按钮应直接回跳 returnTo：{html}"
    );
    // 按钮必须在 `</body>` 之前、`</head>` 之后 —— 放进 head 就不会显示了。
    let button_at = html.find(back_id).unwrap();
    let body_at = html.find("</head>").unwrap();
    let end_at = html.find("</body>").unwrap();
    assert!(body_at < button_at && button_at < end_at, "{html}");

    // 2) 不在白名单里的 returnTo（公网地址）不能写进脚本，退回 history.back()。
    let offsite = get(
        router.clone(),
        "/api/sessions/sess-a/export?inline=1&desktop=1&lang=en&returnTo=https%3A%2F%2Fevil.example%2F",
    )
    .await;
    let offsite_html = offsite.text();
    assert!(!offsite_html.contains("evil.example"), "{offsite_html}");
    assert!(offsite_html.contains("Back to chat"), "{offsite_html}");

    // 3) 浏览器新标签页形态（没有 desktop=1）：也有返回按钮。
    let inline = get(router.clone(), "/api/sessions/sess-a/export?inline=1").await;
    assert!(inline.text().contains(back_id), "{}", inline.text());

    // 4) 下载形态：不注入任何界面元素，html 里也不能出现按钮 id。
    let download = get(router, "/api/sessions/sess-a/export").await;
    assert!(
        download
            .header("content-disposition")
            .unwrap_or_default()
            .starts_with("attachment"),
        "下载形态必须是 attachment"
    );
    let download_html = download.text();
    assert!(!download_html.contains(back_id), "{download_html}");
    assert!(
        !download_html.contains("location.replace"),
        "{download_html}"
    );
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn sessions_export_page_keeps_the_mainline_readable() {
    // 导出页的存在意义是「让人看清楚」。真实会话里工具输出占 76%，全部当正文
    // 平铺就是一锅粥；正文里的 markdown 原先也被 escape 成纯文本。这条用例锁住
    // 三件事：轮次分组、工具/思考降为折叠条、markdown 真渲染。
    let root = fixture_root("sessexport2");
    write_session(
        &root,
        &[
            // 第一轮：提问 + 带 markdown 的回答 + 思考 + 工具调用 + 工具输出
            r#"{"type":"message","id":"u1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"第一个问题"}],"timestamp":1794292905000}}"#,
            r#"{"type":"message","id":"a1","parentId":"u1","timestamp":"2026-11-10T06:41:46.000Z","message":{"role":"assistant","content":[{"type":"thinking","thinking":"先看看文件"},{"type":"text","text":"\u0023\u0023 结论\n\n这里有 **重点** 和 `code`：\n\n- 第一条\n- 第二条"},{"type":"toolCall","toolCallId":"t1","toolName":"read","input":{"filePath":"/tmp/demo/AGENTS.md"}}],"api":"x","provider":"qoder","model":"x","usage":{"input":1,"output":1,"cacheRead":0,"cacheWrite":0,"reasoning":0,"totalTokens":2,"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}},"stopReason":"stop","timestamp":1794292906000}}"#,
            r#"{"type":"message","id":"r1","parentId":"a1","timestamp":"2026-11-10T06:41:47.000Z","message":{"role":"toolResult","toolCallId":"t1","toolName":"read","content":[{"type":"text","text":"\u0023 AGENTS.md\nTOOL OUTPUT SHOULD BE FOLDED"}],"isError":false,"timestamp":1794292907000}}"#,
            // 第二轮
            r#"{"type":"message","id":"u2","parentId":"r1","timestamp":"2026-11-10T06:41:48.000Z","message":{"role":"user","content":[{"type":"text","text":"第二个问题"}],"timestamp":1794292908000}}"#,
        ],
    );
    let html = get(
        app(&root, Path::new("/tmp/demo")),
        "/api/sessions/sess-a/export?inline=1",
    )
    .await
    .text();

    // 轮次：按用户提问切开，编号从 turn-1 起（没有前导段就不该有 turn-0）。
    assert!(html.contains("id=\"turn-1\""), "{html}");
    assert!(html.contains("id=\"turn-2\""), "{html}");
    assert!(
        !html.contains("id=\"turn-0\""),
        "没有前导段就不该出现 turn-0：{html}"
    );
    // 目录：两轮 → 出现目录列表，标题是提问首行。
    assert!(html.contains("toc-item"), "{html}");
    assert!(html.contains("第一个问题"), "{html}");

    // markdown 真渲染（原先全部 escape 成纯文本）。
    assert!(html.contains("<h2>结论</h2>"), "标题没渲染：{html}");
    assert!(html.contains("<strong>重点</strong>"), "粗体没渲染：{html}");
    assert!(
        html.contains("<code>code</code>"),
        "行内 code 没渲染：{html}"
    );
    assert!(html.contains("<li>第一条</li>"), "列表没渲染：{html}");

    // 工具调用与工具输出都在折叠区（默认收起），且带真实工具名。
    assert!(
        html.contains("<details class=\"tool\">"),
        "工具区不是折叠块：{html}"
    );
    assert!(html.contains("tool-name\">read<"), "工具名丢了：{html}");
    assert!(
        !html.contains("<details class=\"tool\" open>"),
        "工具区不该默认展开：{html}"
    );
    assert!(
        html.contains("<details class=\"thinking\">"),
        "思考不是折叠块：{html}"
    );
    assert!(
        !html.contains("<pre>null</pre>"),
        "工具参数不能是 null：{html}"
    );
    // 思考与工具输出的**正文**不能出现在主线（`main` 里只能有回答的 markdown）。
    let mains: Vec<&str> = html
        .split("<div class=\"main\">")
        .skip(1)
        .filter_map(|chunk| chunk.split("</div>").next())
        .collect();
    let mainline = mains.join("\n");
    assert!(
        !mainline.contains("TOOL OUTPUT SHOULD BE FOLDED"),
        "工具输出漏进了主线：{mainline}"
    );
    assert!(
        !mainline.contains("先看看文件"),
        "思考正文漏进了主线：{mainline}"
    );

    // 时间戳（原先一个都没渲染）。
    assert!(html.contains("<time>"), "没有时间戳：{html}");
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn sessions_export_page_pairs_each_tool_call_with_its_result() {
    // 结构问题：v3 文件里「工具调用」和「工具结果」是**两条独立的消息**，
    // 调用在 assistant 的 `content[].toolCall` 里，结果是一条单独的
    // `role:"toolResult"`，二者只靠 `toolCall.id` ↔ `toolResult.toolCallId`
    // 关联。原先两边各渲染一条折叠条、靠相邻摆放暗示关系，于是同一次调用
    // 在页面上出现两次，中间一旦夹了别的消息关系就断了。
    //
    // 这条用例锁住「按 id 配成一个块」，以及三种边界：正常输出、失败、
    // 没有结果。同时锁住配对键的两个名字（`id` 原文 / `toolCallId` 归一化后）。
    let root = fixture_root("sessexportpair");
    write_session(
        &root,
        &[
            r#"{"type":"message","id":"u1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"看下代码"}],"timestamp":1794292905000}}"#,
            // 一条 assistant 同时发三个调用：v3 原始形状 `id`/`name`/`arguments`。
            r#"{"type":"message","id":"a1","parentId":"u1","timestamp":"2026-11-10T06:41:46.000Z","message":{"role":"assistant","content":[{"type":"text","text":"我先查一下。"},{"type":"toolCall","id":"call_ok","name":"read","arguments":{"filePath":"/tmp/demo/a.rs"}},{"type":"toolCall","id":"call_bad","name":"bash","arguments":{"command":"cargo test"}},{"type":"toolCall","id":"call_lost","name":"grep","arguments":{"pattern":"foo"}}],"timestamp":1794292906000}}"#,
            r#"{"type":"message","id":"t1","parentId":"a1","timestamp":"2026-11-10T06:41:47.000Z","message":{"role":"toolResult","toolCallId":"call_ok","toolName":"read","isError":false,"content":[{"type":"text","text":"第一行输出\n第二行输出\n第三行输出"}],"timestamp":1794292907000}}"#,
            r#"{"type":"message","id":"t2","parentId":"t1","timestamp":"2026-11-10T06:41:48.000Z","message":{"role":"toolResult","toolCallId":"call_bad","toolName":"bash","isError":true,"content":[{"type":"text","text":"error: test failed"}],"timestamp":1794292908000}}"#,
            // call_lost 故意没有对应的结果消息。
            r#"{"type":"message","id":"a2","parentId":"t2","timestamp":"2026-11-10T06:41:49.000Z","message":{"role":"assistant","content":[{"type":"text","text":"查完了。"}],"timestamp":1794292909000}}"#,
        ],
    );
    let html = get(
        app(&root, Path::new("/tmp/demo")),
        "/api/sessions/sess-a/export?inline=1&lang=zh-CN",
    )
    .await
    .text();
    // 只去掉 `<style>` 块再断言：样式表里有 `.tool-part` 这类选择器，
    // 不剔除会让「出现几次」的计数把 CSS 也算进去。
    let body = {
        let mut out = String::new();
        let mut rest: &str = &html;
        while let Some(start) = rest.find("<style>") {
            out.push_str(&rest[..start]);
            match rest[start..].find("</style>") {
                Some(end) => rest = &rest[start + end + "</style>".len()..],
                None => break,
            }
        }
        out.push_str(rest);
        out
    };

    // 1) 三次调用 → 三个折叠块，不是一个调用 + 一个结果各占一块（那会是 5 个）。
    let blocks: Vec<&str> = body
        .match_indices("<details class=\"tool")
        .map(|(i, _)| &body[i..])
        .collect();
    assert_eq!(blocks.len(), 3, "每个调用与它的结果应合成一个块：{body}");

    // 2) 每块都带「参数」与「结果」两段（结构统一，不因有没有结果而变形）。
    let part_count = body.matches("<div class=\"tool-part").count();
    assert_eq!(part_count, 6, "三个块各两段：{body}");

    // 3) 正常结果：输出进了块的「结果」段，并给出行数。
    assert!(body.contains("第三行输出"), "结果正文丢了：{body}");
    assert!(
        body.contains("<span class=\"tool-count\">3 行</span>"),
        "结果行数没标：{body}"
    );

    // 4) 失败结果：块带 is-error，摘要上有「失败」，且输出仍在。
    assert!(
        body.contains("class=\"tool is-error\""),
        "失败态没标：{body}"
    );
    assert!(
        body.contains("<span class=\"tool-error\">失败</span>"),
        "失败标记没渲染：{body}"
    );
    assert!(body.contains("error: test failed"), "失败输出丢了：{body}");

    // 5) 没有结果：明说一句，而不是默默只剩参数。
    assert!(body.contains("没有记录到结果"), "缺结果时应明说：{body}");

    // 6) 工具输出不能漏进主线（main 里只该有回答的 markdown）。
    let mains: Vec<&str> = body
        .split("<div class=\"main\">")
        .skip(1)
        .filter_map(|chunk| chunk.split("</div>").next())
        .collect();
    let mainline = mains.join("\n");
    assert!(
        !mainline.contains("error: test failed") && !mainline.contains("第一行输出"),
        "工具输出漏进了主线：{mainline}"
    );

    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn sessions_export_page_shows_system_prompt_and_left_outline() {
    // 系统提示词存在 `message.sections` 里（`content` 是空串）。同一分支上
    // 会有多条（切工具 / 换模型重发），后面的是**增量**：实测一份真实会话
    // 后两条只带 `tools`+`rules`，`project_context` 只在第一条里。只读最后
    // 一条会让面板只剩两个分节——这条用例锁住「合并而非只取最后一条」。
    let root = fixture_root("sessexport3");
    write_session(
        &root,
        &[
            r##"{"type":"message","id":"s1","parentId":null,"timestamp":"2026-11-10T06:41:40.000Z","message":{"role":"system","content":"","sections":{"preamble":"你是助手","tools":"<tools>read</tools>","project_context":"AGENTS.md 全文","skills":"技能清单","cwd":"/tmp/demo"},"timestamp":1794292900000}}"##,
            r##"{"type":"message","id":"u1","parentId":"s1","timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"问题一"}],"timestamp":1794292905000}}"##,
            // 第二条 system：增量，只重写 tools/rules，不该把前面的分节冲掉。
            r##"{"type":"message","id":"s2","parentId":"u1","timestamp":"2026-11-10T06:41:46.000Z","message":{"role":"system","content":"","sections":{"tools":"<tools>read,bash</tools>","rules":"行为准则"},"timestamp":1794292906000}}"##,
        ],
    );
    let html = get(
        app(&root, Path::new("/tmp/demo")),
        "/api/sessions/sess-a/export?inline=1&lang=zh-CN",
    )
    .await
    .text();

    // 1) 系统提示词作为一个独立块 + 大纲首项。
    assert!(
        html.contains("id=\"system-prompt\""),
        "没有系统提示词块：{html}"
    );
    assert!(html.contains("toc-system"), "大纲里没有系统项：{html}");

    // 2) 合并而不是只取最后一条：第一条独有的分节必须还在。
    assert!(
        html.contains("角色"),
        "preamble 分节丢了（只取了最后一条）：{html}"
    );
    assert!(
        html.contains("项目上下文"),
        "project_context 丢了（只取了最后一条）：{html}"
    );
    assert!(
        html.contains("技能"),
        "skills 丢了（只取了最后一条）：{html}"
    );
    assert!(html.contains("AGENTS.md 全文"), "{html}");

    // 3) 同名分节以后者为准。
    assert!(html.contains("read,bash"), "同名分节未按后者覆盖：{html}");
    assert!(
        !html.contains("<tools>read</tools>"),
        "旧 tools 分节还在：{html}"
    );

    // 4) 左侧大纲是常驻布局，不是可折叠的顶栏下拉。
    assert!(
        html.contains("class=\"outline\""),
        "大纲不是左侧常驻：{html}"
    );
    assert!(
        !html.contains("<nav class=\"toc\">"),
        "旧的可折叠顶栏目录还在：{html}"
    );
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn sessions_export_page_hints_escape_and_yields_to_overlay_titlebar() {
    // 两件事：
    // 1) Esc 也能返回，但这个手势本身没有可见线索——进页面必须给提示，
    //    否则「支持 Esc」等于不存在。
    // 2) 覆盖式标题栏（macOS 桌面壳）下红绿灯浮在网页内容上，左侧大纲若不
    //    往下让位，第一项「会话目录」正好被按钮盖住（实际截图量出来的）。
    let root = fixture_root("sessexport4");
    write_session(
        &root,
        &[
            r#"{"type":"message","id":"u1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"问题"}],"timestamp":1794292905000}}"#,
        ],
    );
    let router = app(&root, Path::new("/tmp/demo"));

    // 1) 中文页面展示形态：Esc 提示是独立的 toast（不在返回按钮容器里），
    //    文案不重复那个键帽。
    let zh = get(
        router.clone(),
        "/api/sessions/sess-a/export?inline=1&lang=zh-CN",
    )
    .await
    .text();
    assert!(zh.contains("toiler-esc-hint"), "没有 Esc 提示：{zh}");
    assert!(
        zh.contains("class=\"toiler-toast\" id=\"toiler-esc-hint\""),
        "提示不是 toast 形态：{zh}"
    );
    // toast 必须和返回按钮平级（底部浮层），不能挤在右上角按钮旁边。
    // 不锚定字符间距：注入片段用的是真实换行，元素之间会有 `\n`。
    let toast_at = zh.find("id=\"toiler-esc-hint\"").unwrap();
    let button_close = zh.find("</button></div>").unwrap();
    assert!(button_close < toast_at, "toast 没有脱离返回按钮容器：{zh}");
    assert!(zh.contains("<kbd>Esc</kbd>"), "提示里没有键帽：{zh}");
    assert!(
        zh.contains("<kbd>Esc</kbd><span>返回对话"),
        "键帽后面的文案不该再写一遍 Esc：{zh}"
    );
    // 点掉提示的入口，以及「同一次停留不反复弹」的去重键。
    assert!(zh.contains("toiler-toast-close"), "提示不能关闭：{zh}");
    assert!(zh.contains("toiler-esc-hint-shown"), "提示没有去重：{zh}");

    // 2) toast 背景必须走主题变量（深浅色各一套），不能写死颜色——
    //    写死的话切主题时它还是那一坨。
    assert!(zh.contains("background:var(--toast-bg)"), "{zh}");
    assert!(zh.contains("color:var(--toast-ink)"), "{zh}");
    // 浅色默认 + 系统深色 + 显式深色 + 显式浅色 = 4 份定义（后两者是给
    // `?theme=` 用的，见 `sessions_export_page_honours_the_app_theme_over_the_system`）。
    // 这里只要求「每份都带 toast 变量」，不锁具体份数——否则以后多一种
    // 主题注入方式就得改这条断言。
    let toast_vars = zh.matches("--toast-bg:").count();
    assert!(
        toast_vars >= 2,
        "toast 变量至少要有浅色与深色两套，实际 {toast_vars} 份：{zh}"
    );

    // 3) 英文页面同样有提示，文案跟着语言走。
    let en = get(
        router.clone(),
        "/api/sessions/sess-a/export?inline=1&lang=en",
    )
    .await
    .text();
    assert!(
        en.contains("<kbd>Esc</kbd><span>to go back"),
        "英文提示不对：{en}"
    );

    // 4) overlayChrome=1 才挂 overlay-chrome，并带出侧栏让位的规则。
    let overlay = get(
        router.clone(),
        "/api/sessions/sess-a/export?inline=1&overlayChrome=1&lang=zh-CN",
    )
    .await
    .text();
    assert!(
        overlay.contains("class=\"overlay-chrome\""),
        "没有挂 overlay class：{overlay}"
    );
    assert!(
        overlay.contains(".overlay-chrome .outline-inner"),
        "没有侧栏让位规则：{overlay}"
    );

    // 5) 普通浏览器（不带 overlayChrome）不该有那条让位规则生效。
    let plain = get(router, "/api/sessions/sess-a/export?inline=1&lang=zh-CN")
        .await
        .text();
    assert!(
        !plain.contains("class=\"overlay-chrome\""),
        "浏览器场景误挂 overlay class：{plain}"
    );
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn sessions_export_page_honours_the_app_theme_over_the_system() {
    // 前端 `AppShell.handleViewFullHistory` 把**已解析**的主题传成 `?theme=`。
    //
    // 回归的是一个真实报告：「浅色主题在完整历史页不生效」。根因是导出页只看
    // `prefers-color-scheme`（系统深浅色），根本不知道应用里手动选了什么：
    // 系统深色 + 应用里选浅色 → 导出页永远黑着。
    let root = fixture_root("sessexporttheme");
    write_session(
        &root,
        &[
            r#"{"type":"message","id":"m1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"hi"}],"timestamp":1794292905000}}"#,
        ],
    );
    let router = app(&root, Path::new("/tmp/demo"));

    let light = get(
        router.clone(),
        "/api/sessions/sess-a/export?inline=1&theme=light&lang=zh-CN",
    )
    .await
    .text();
    let dark = get(
        router.clone(),
        "/api/sessions/sess-a/export?inline=1&theme=dark&lang=zh-CN",
    )
    .await
    .text();
    let auto = get(router, "/api/sessions/sess-a/export?inline=1&lang=zh-CN")
        .await
        .text();

    // 1) 显式主题必须落到 `<html>` 上。
    assert!(
        light.contains("<html lang=\"zh-CN\" class=\"theme-light\">"),
        "浅色主题没有挂到 html 上：{light}"
    );
    assert!(
        dark.contains("<html lang=\"zh-CN\" class=\"theme-dark\">"),
        "深色主题没有挂到 html 上：{dark}"
    );
    // 不传（auto）时不能挂类，否则系统偏好就被架空了。
    assert!(
        auto.starts_with("<!doctype html>\n<html lang=\"zh-CN\">"),
        "auto 不该挂主题类：{auto}"
    );

    // 2) 浏览器原生部件（滚动条、表单控件）也要跟着走，
    //    否则浅色页面里拖出一条黑滚动条。
    assert!(
        light.contains("<meta name=\"color-scheme\" content=\"light\">"),
        "浅色缺少 color-scheme：{light}"
    );
    assert!(
        dark.contains("<meta name=\"color-scheme\" content=\"dark\">"),
        "深色缺少 color-scheme：{dark}"
    );

    // 3) 关键：显式类必须**能压过** `@media (prefers-color-scheme:dark)`。
    //    否则「系统深色 + 应用选浅色」依旧无效。类选择器 `html.theme-light`
    //    权重 (0,1,1) 高于 `:root` (0,1,0)，所以只要它存在就能胜出。
    for (name, html, class) in [
        ("light", &light, "html.theme-light{"),
        ("dark", &dark, "html.theme-dark{"),
    ] {
        assert!(
            html.contains(class),
            "{name} 主题缺少对应的 CSS 规则，显式主题会失效"
        );
        // 浅色规则里必须真的把 --bg 改回浅色值（不能是个空壳）。
        let at = html.find(class).unwrap();
        let block = &html[at..(at + 400).min(html.len())];
        assert!(block.contains("--bg:"), "{name} 的主题块没有变量：{block}");
    }
    // 浅色块里的底色必须是浅色（不是深色值）。
    let light_at = light.find("html.theme-light{").unwrap();
    assert!(
        light[light_at..].starts_with("html.theme-light{--bg:#fbfbfa"),
        "浅色规则里的 --bg 不是浅色值"
    );

    // 4) 两条 media/类规则共用同一份深色变量，不能各写一份跑偏。
    let media_at = dark
        .find("@media (prefers-color-scheme:dark){:root{")
        .unwrap();
    let dark_at = dark.find("html.theme-dark{").unwrap();
    assert!(media_at < dark_at, "media 规则应在后，显式主题才能覆盖");
    let media_vars = &dark[media_at..];
    let media_vars = &media_vars[..media_vars.find("}}").unwrap()];
    let class_vars = &dark[dark_at..];
    let class_vars = &class_vars[..class_vars.find('}').unwrap()];
    assert_eq!(
        media_vars.replace("@media (prefers-color-scheme:dark){:root{", ""),
        class_vars.replace("html.theme-dark{", ""),
        "深色变量必须是同一份（单一来源）"
    );

    // 5) 不认识的 theme 值（或 auto）不能乱挂类。
    let bogus = get(
        app(&root, Path::new("/tmp/demo")),
        "/api/sessions/sess-a/export?inline=1&theme=purple",
    )
    .await
    .text();
    assert!(
        !bogus.contains("class=\"theme-"),
        "无法识别的 theme 不该挂类：{bogus}"
    );

    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn sessions_export_page_script_survives_line_joining() {
    // 回归：导出页注入的脚本一旦被压成一行（Rust 字符串里的行尾 `\` 会吃掉
    // 换行），里面的 `//` 单行注释就会拾掉后面的所有代码和收尾的 `})()`，
    // 于是整段脚本语法错误、完全不执行——返回按钮和 Esc 一起失效。
    // 断言不靠跑 JS（本机不一定有 node），而是检查两件必顶：
    // 1) 脚本里不能有 `//` 注释夹在代码中（只有整行注释才安全，而整行注释
    //    在压平后就不安全，所以干脆禁止）；
    // 2) 每行长度合理，且 `})()` 收尾与 `Escape` 监听在同一个可解析结构里。
    let root = fixture_root("sessexportscript");
    write_session(
        &root,
        &[
            r#"{"type":"message","id":"m1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"hi"}],"timestamp":1794292905000}}"#,
        ],
    );
    let html = get(
        app(&root, Path::new("/tmp/demo")),
        "/api/sessions/sess-a/export?inline=1&desktop=1&lang=zh-CN",
    )
    .await
    .text();

    let start = html.find("<script>").expect("没有注入脚本");
    let end = html[start..].find("</script>").unwrap() + start;
    let script = &html[start + "<script>".len()..end];

    // 1) 脚本里不允许出现 `//`（无论行内还是整行）：一旦被压平就会变灾难。
    assert!(
        !script.contains("//"),
        "注入脚本里不能有 // 注释（行尾 `\\` 会压平换行，注释会吃掉后续代码）：{script}"
    );

    // 2) 脚本必须是多行的：压平的直接症状就是全挤一行。
    assert!(
        script.lines().count() > 5,
        "脚本被压成了一行，说明用了字符串行尾续行：{script}"
    );

    // 3) 几个关键片段都在，且 `})()` 在所有监听之后（收尾没被吃掉）。
    let escape_at = script.find("Escape").expect("没有 Esc 监听");
    let close_at = script.rfind("})();").expect("脚本没有正确收尾");
    assert!(
        escape_at < close_at,
        "Esc 监听在收尾之后，脚本不完整：{script}"
    );

    // 4) 按钮点击监听与 Esc 必须共用同一个 go()，不能重复实现两套回跳。
    assert!(
        script.contains("button.addEventListener(\"click\", go)"),
        "{script}"
    );
    assert!(
        script.contains("if (event.key === \"Escape\") go();"),
        "{script}"
    );

    std::fs::remove_dir_all(&root).ok();
}

// ============================================================================
// 4) 其它首屏 route
// ============================================================================

#[tokio::test]
async fn home_and_default_cwd_answer_the_shapes_the_shell_needs() {
    let root = fixture_root("home");
    let body = get(app(&root, &root), "/api/home").await.json();
    assert!(body["home"].as_str().is_some());

    let reply = call(
        app(&root, &root),
        "POST",
        "/api/default-cwd",
        Some("{}"),
        &[],
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert!(reply.json()["cwd"].as_str().is_some());
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn tools_settings_hides_the_powershell_group_on_non_windows() {
    // 前端 SettingsPanel 依赖：`GET /api/tools/settings` 只要**失败**（原先是缺路由
    // → 404），常规页就会渲染「Shell 工具」这一组，并把 error 原文当红字显示出来
    // （就是设置页里那条莫名其妙的 "Not found"）。`isWindows === false` 时整组不渲染。
    let root = fixture_root("tools-settings");
    let reply = get(app(&root, &root), "/api/tools/settings").await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    assert_eq!(body["isWindows"], cfg!(windows));
    assert_eq!(
        body["powerShellEnabled"], false,
        "toiler 的 shell 工具是 bash，没有 PowerShell 通道"
    );

    // PUT 只在 Windows 的 pi 上有意义，这里给明确错误而不是静默成功。
    let put = call(
        app(&root, &root),
        "PUT",
        "/api/tools/settings",
        Some("{\"enabled\":true}"),
        &[],
    )
    .await;
    assert_eq!(put.status, StatusCode::NOT_IMPLEMENTED, "{}", put.text());
}

#[tokio::test]
async fn queue_modes_route_round_trips_and_never_404s() {
    // 前端 `SettingsPanel` 一挂载就 `GET /api/queue-modes`，**只要失败**（原先缺路由
    // → 静态兜底的 `{"error":"Not found"}`），它就把 error 原文画成「聊天」分组
    // 末尾的一行红字 —— 位置正好在「完成提示音」下面，就是用户看到的那条 "Not found"。
    let root = fixture_root("queue-modes");
    let agent_dir = fixture_root("queue-modes-agent");

    let reply = get(
        app_with_agent_dir(&root, &root, Some(&agent_dir)),
        "/api/queue-modes",
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    // 没配过 = pi 的默认值（一条一条投），不是「未配置」，更不该是 404。
    assert_eq!(body["steeringMode"], "one-at-a-time");
    assert_eq!(body["followUpMode"], "one-at-a-time");

    // 两个都给：返回写盘后的完整一对。
    let put = call(
        app_with_agent_dir(&root, &root, Some(&agent_dir)),
        "PUT",
        "/api/queue-modes",
        Some(r#"{"steeringMode":"all","followUpMode":"all"}"#),
        &[],
    )
    .await;
    assert_eq!(put.status, StatusCode::OK, "{}", put.text());
    assert_eq!(put.json()["steeringMode"], "all");
    assert_eq!(put.json()["followUpMode"], "all");

    // rpi 的队列模式在 `AgentHarness::create` 时就定下来（没有运行期 setter），
    // 所以这份文件是「新会话按什么模式投递」的唯一依据，必须真的落盘。
    let text = std::fs::read_to_string(agent_dir.join("settings.json")).unwrap();
    assert!(text.contains("\"steeringMode\": \"all\""), "{text}");
    assert!(text.contains("\"followUpMode\": \"all\""), "{text}");

    // 只给一个：另一个保持原值（不是被重置成默认）。
    let partial = call(
        app_with_agent_dir(&root, &root, Some(&agent_dir)),
        "PUT",
        "/api/queue-modes",
        Some(r#"{"followUpMode":"one-at-a-time"}"#),
        &[],
    )
    .await;
    assert_eq!(partial.status, StatusCode::OK, "{}", partial.text());
    assert_eq!(partial.json()["steeringMode"], "all");
    assert_eq!(partial.json()["followUpMode"], "one-at-a-time");

    // 非法值与「什么都不给」：400 + 可读原因。前端会把这条画成红字，不能是空串。
    let bad = call(
        app_with_agent_dir(&root, &root, Some(&agent_dir)),
        "PUT",
        "/api/queue-modes",
        Some(r#"{"steeringMode":"sometimes"}"#),
        &[],
    )
    .await;
    assert_eq!(bad.status, StatusCode::BAD_REQUEST, "{}", bad.text());
    assert!(
        bad.json()["error"]
            .as_str()
            .is_some_and(|e| e.contains("steeringMode")),
        "{}",
        bad.text()
    );

    let empty = call(
        app_with_agent_dir(&root, &root, Some(&agent_dir)),
        "PUT",
        "/api/queue-modes",
        Some("{}"),
        &[],
    )
    .await;
    assert_eq!(empty.status, StatusCode::BAD_REQUEST, "{}", empty.text());

    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
}

#[tokio::test]
async fn cwd_validate_returns_project_identity() {
    // 前端的项目切换器直接用这三个字段建项目条目。
    let root = fixture_root("cwdvalidate");
    let agent_dir = fixture_root("cwdvalidate-agent");
    let project = root.join("proj");
    std::fs::create_dir_all(&project).unwrap();
    let body = call(
        app_with_agent_dir(&root, &root, Some(&agent_dir)),
        "POST",
        "/api/cwd/validate",
        Some(&format!(r#"{{"cwd":"{}"}}"#, project.to_string_lossy())),
        &[],
    )
    .await
    .json();
    assert_eq!(body["success"], true);
    assert_eq!(body["cwd"], project.to_string_lossy().as_ref());
    assert!(body["projectRoot"].as_str().is_some());
    assert!(body["projectKey"].as_str().is_some());

    // 项目必须登记到**隔离库**里，而不是用户的 ~/.agents/toiler/work.sqlite
    assert!(agent_dir.join("work.sqlite").exists(), "应写进隔离的项目库");
    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
}

#[tokio::test]
async fn cwd_browse_lists_directories_only() {
    let root = fixture_root("cwdbrowse");
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::write(root.join("file.txt"), "x").unwrap();

    let url = format!(
        "/api/cwd/browse?path={}",
        url_encode(&root.to_string_lossy())
    );
    let body = get(app(&root, &root), &url).await.json();
    let names: Vec<&str> = body["directories"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|entry| entry["name"].as_str().or_else(|| entry.as_str()))
        .collect();
    assert!(names.contains(&"sub"), "{body}");
    assert!(!names.contains(&"file.txt"), "浏览目录不该列文件：{body}");
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn models_exposes_provider_and_id_for_the_picker() {
    // 对应前端 `useAgentSession.ts:loadModels()` + `ChatInput.tsx:modelOptions`：
    // 它们读的是 `modelList`（数组）与 `models`（`Record<string,string>`）。
    // 两者必须同时存在且形状正确，否则下拉框渲染会在排序时抛错、整页白屏。
    let root = fixture_root("models");
    let body = get(app(&root, &root), "/api/models").await.json();
    assert!(body["models"].is_object(), "models 必须是字典：{body}");
    assert!(body["modelList"].is_array(), "modelList 必须是数组：{body}");
    assert!(body.get("source").is_some());
    assert!(body["defaultModel"].is_null() || body["defaultModel"].is_object());
    assert!(body["thinkingLevels"].is_object());
    assert!(body["thinkingLevelMaps"].is_object());
    assert!(body["thinkingLevelPins"].is_object());
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn models_dict_and_list_share_the_same_keys() {
    // 对应前端 `ChatInput.tsx:modelOptions`：它优先用 `modelList`，拿不到就回退
    // 到 `Object.entries(models)`。两条路径必须给出同一批模型，否则下拉框会
    // 随响应形式忽多忽少（特别是 `models` 是数组时就完全错乱了）。
    let root = fixture_root("models2");
    let body = get(app(&root, &root), "/api/models").await.json();
    let dict = body["models"].as_object().expect("models 必须是字典");
    let list = body["modelList"].as_array().expect("modelList 必须是数组");
    assert_eq!(dict.len(), list.len(), "{body}");
    for item in list {
        let provider = item["provider"].as_str().unwrap();
        let id = item["id"].as_str().unwrap();
        // 键是 `provider:id`（**冒号**），不是 `provider/id`。
        let key = format!("{provider}:{id}");
        assert!(dict.contains_key(&key), "缺字典键 {key}：{body}");
        assert_eq!(dict[&key], item["name"], "两个字典的显示名不一致");
    }
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn auth_provider_lists_come_from_the_builtin_catalog() {
    // 对应设置页「模型 → 添加模型 → 供应商」面板（`components/ModelsConfig.tsx`
    // 里的 `AddProviderPicker` 与 `loadOAuthProviders` / `loadApiKeyProviders`）：
    //   * 「订阅」区   ← `GET /api/auth/providers`（pi 的 `buildOAuthProviderList`）
    //   * 「API Key」区 ← `GET /api/auth/all-providers`（pi 的 `buildApiKeyProviderList`）
    //
    // 阶段 5 之前：前一个只遍历 `models.json`（用户在里边写全 `apiKey` 时就是空
    // 数组），后一个恒返回 `[]` —— 面板里只剩「OpenAI / Anthropic compatible」
    // 一张自定义卡片。现在供应商来自写死的内置表（`crate::builtin_providers`，
    // pi SDK 的 42 家 provider 目录）。
    let root = fixture_root("auth-providers");
    let agent = root.join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    let router = app_with_agent_dir(&root, &root, Some(&agent));

    let api_key = get(router.clone(), "/api/auth/all-providers").await.json();
    let api_key_rows = api_key["providers"]
        .as_array()
        .expect("providers 必须是数组");
    let mut api_key_ids: Vec<&str> = api_key_rows
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    api_key_ids.sort_unstable();
    // 42 家里只有 openai-codex 不声明 API Key 登录；加上 pi-desktop 自注册的
    // `apisets`（每家都声明 API Key）共 42。
    assert_eq!(api_key_ids.len(), 42, "{api_key}");
    assert!(api_key_ids.contains(&"anthropic"));
    assert!(api_key_ids.contains(&"deepseek"));
    assert!(api_key_ids.contains(&"apisets"));
    assert!(api_key_ids.contains(&"zai"));
    assert!(!api_key_ids.contains(&"openai-codex"));
    assert!(!api_key_ids.contains(&"qoder-cn"));

    let anthropic = api_key_rows
        .iter()
        .find(|row| row["id"] == "anthropic")
        .unwrap();
    assert_eq!(anthropic["displayName"], "Anthropic");
    assert_eq!(anthropic["baseUrl"], "https://api.anthropic.com");
    assert_eq!(anthropic["configured"], false);
    assert_eq!(anthropic["modelCount"], 17);
    assert_eq!(anthropic["supportsOAuth"], true);

    let oauth = get(router, "/api/auth/providers").await.json();
    let oauth_rows = oauth["providers"].as_array().expect("providers 必须是数组");
    let mut oauth_ids: Vec<&str> = oauth_rows
        .iter()
        .map(|row| row["id"].as_str().unwrap())
        .collect();
    oauth_ids.sort_unstable();
    assert_eq!(
        oauth_ids,
        vec![
            "anthropic",
            "github-copilot",
            "kimi-coding",
            "meta",
            "openai",
            "openai-codex",
            "openrouter",
            "qoder-cn",
            "radius",
            "xai",
        ],
        "{oauth}"
    );
    // pi-desktop 自注册的订阅家：卡片标题取 `oauth.name`
    let qoder = oauth_rows
        .iter()
        .find(|row| row["id"] == "qoder-cn")
        .unwrap();
    assert_eq!(qoder["name"], "Qoder CN (subscription)");
    assert_eq!(qoder["supportsApiKey"], false);
    // 面板卡片标题取的是 OAuth 名（不是 provider.name），openai-codex 被 pi 的
    // `OAUTH_DISPLAY_NAMES` 改成 `ChatGPT Plus/Pro`。
    let codex = oauth_rows
        .iter()
        .find(|row| row["id"] == "openai-codex")
        .unwrap();
    assert_eq!(codex["name"], "ChatGPT Plus/Pro");
    assert_eq!(codex["supportsApiKey"], false);
    assert_eq!(codex["loggedIn"], false);

    // 面板总数：42（API Key）+ 10（订阅）+ 1（自定义卡片）= pi 的 53 张。
    assert_eq!(api_key_rows.len() + oauth_rows.len() + 1, 53);
    std::fs::remove_dir_all(&root).ok();
}

/// 建一个隔离的 `AppState`（`qoder-cn` 的用例要拿目录与令牌，不只是 Router）。
fn state_with_agent_dir(sessions_root: &Path, cwd: &Path, agent_dir: &Path) -> AppState {
    let catalog = ModelCatalog::from_config(json!({ "providers": {} }), None).unwrap();
    AppState::with_cwd(sessions_root, catalog, cwd)
        .with_stores(
            toiler_server::auth::AuthStore::new(agent_dir.join("auth.json")),
            toiler_server::models_json::ModelsFile::at(agent_dir.join("models.json")),
            toiler_server::settings::SettingsFile::at(agent_dir.join("settings.json")),
            toiler_server::projects::ProjectStore::at(agent_dir.join("work.sqlite")),
            toiler_server::trust::TrustStore::at(agent_dir.join("trust.json")),
        )
        .with_binding("127.0.0.1", 30141)
}

#[tokio::test]
async fn qoder_cn_relay_requires_the_token_and_a_login() {
    // 对应 `qoder_cn::proxy`：rpi 的 provider 只能按 baseUrl 发标准 OpenAI 请求，
    // 所以 `qoder-cn` 的模型 baseUrl 指向本进程的
    // `POST /qoder-cn/{token}/v1/chat/completions`。这条端点会带着账号凭据刷上游
    // 额度，因此两件事必须成立：
    //   1. 路径令牌对不上 → 403（令牌是进程内随机串，只有内嵌目录知道）；
    //   2. 没登录 → 502 + 中文提示（前端把这条消息原样显示给用户）。
    let root = fixture_root("qoder-relay");
    let agent = root.join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    let state = state_with_agent_dir(&root, &root, &agent);
    let token = state.qoder_cn_token();
    let router = routes::router(state);

    let body = json!({
        "model": "gfmodel",
        "messages": [{"role": "user", "content": "hi"}],
    })
    .to_string();

    // 令牌不匹配
    let reply = call(
        router.clone(),
        "POST",
        "/qoder-cn/not-the-token/v1/chat/completions",
        Some(&body),
        &[],
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", reply.text());

    // 令牌正确但 auth.json 里没有 qoder-cn 凭据
    let reply = call(
        router,
        "POST",
        &format!("/qoder-cn/{token}/v1/chat/completions"),
        Some(&body),
        &[],
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_GATEWAY, "{}", reply.text());
    let payload = reply.json();
    let message = payload["error"]["message"].as_str().unwrap_or("");
    assert!(message.contains("未登录"), "{payload}");
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn qoder_cn_models_are_visible_only_while_subscribed() {
    // 对应对话模型下拉与设置页的模型列表：未登录不应有内置模型，登录后才使用静态兜底。
    let root = fixture_root("qoder-models");
    let state = state_with_agent_dir(&root, &root, &root);
    let router = routes::router(state.clone());
    let settings_url = "/api/models-config/enabled?provider=qoder-cn";

    state.attach_builtin_providers();
    let body = get(router.clone(), "/api/models").await.json();
    assert_eq!(body["modelList"], json!([]), "{body}");
    assert_eq!(body["models"], json!({}), "{body}");
    assert_eq!(body["defaultModel"], Value::Null, "{body}");
    let body = get(router.clone(), settings_url).await.json();
    assert_eq!(body["models"], json!([]), "{body}");

    // 模拟登录成功落盘，不调用真实订阅接口。
    state
        .auth()
        .set(
            "qoder-cn",
            json!({"type": "oauth", "access": "test-access"}),
        )
        .unwrap();
    let token = state.qoder_cn_token();
    assert!(state.attach_qoder_cn(), "第一次注入应生效");
    assert!(!state.attach_qoder_cn(), "重复注入应幂等");
    let body = get(router.clone(), "/api/models").await.json();
    assert_eq!(
        body["modelList"].as_array().map(Vec::len),
        Some(15),
        "{body}"
    );
    let body = get(router.clone(), settings_url).await.json();
    assert_eq!(body["models"].as_array().map(Vec::len), Some(15), "{body}");

    let catalog = state.catalog();
    let qoder: Vec<&toiler_server::catalog::ModelEntry> = catalog
        .entries
        .iter()
        .filter(|entry| entry.provider == "qoder-cn")
        .collect();
    assert_eq!(qoder.len(), 15, "内置目录 15 条");
    assert_eq!(qoder[0].id, "auto");
    assert_eq!(qoder[0].context_window, 200_000);
    let model = catalog
        .models
        .iter()
        .find(|model| model.id == "auto")
        .expect("rpi 模型");
    assert_eq!(
        model.base_url,
        format!("http://127.0.0.1:30141/qoder-cn/{token}")
    );

    let reply = call(
        router.clone(),
        "POST",
        "/api/auth/logout/qoder-cn",
        None,
        &[],
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = get(router.clone(), "/api/models").await.json();
    assert_eq!(body["modelList"], json!([]), "{body}");
    assert_eq!(body["defaultModel"], Value::Null, "{body}");
    let body = get(router, settings_url).await.json();
    assert_eq!(body["models"], json!([]), "{body}");
    assert!(!state
        .catalog()
        .providers
        .iter()
        .any(|p| p.id() == "qoder-cn"));
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn qoder_cn_custom_models_do_not_require_a_subscription() {
    // 用户从设置页导入同名的自定义供应商时，不应被内置订阅的登录条件隐藏。
    let root = fixture_root("qoder-custom-models");
    let state = state_with_agent_dir(&root, &root, &root);
    state
        .models_file()
        .write(&json!({"providers": {"qoder-cn": {
            "api": "openai-completions",
            "baseUrl": "https://example.invalid/v1",
            "apiKey": "test-key",
            "models": [{"id": "custom-model"}]
        }}}))
        .unwrap();
    state.reload_catalog_from_models_file().await.unwrap();

    let router = routes::router(state);
    let body = get(router.clone(), "/api/models").await.json();
    assert_eq!(
        body["modelList"].as_array().map(Vec::len),
        Some(1),
        "{body}"
    );
    assert_eq!(body["modelList"][0]["id"], "custom-model", "{body}");
    let body = get(router, "/api/models-config/enabled?provider=qoder-cn")
        .await
        .json();
    assert_eq!(body["models"].as_array().map(Vec::len), Some(1), "{body}");
    assert_eq!(body["models"][0]["id"], "custom-model", "{body}");
    std::fs::remove_dir_all(&root).ok();
}

/// `apisets`（设置页里的 **Coding**）的一套缓存 + 凭据。
///
/// 形状逐字对齐 pi 写的 `models-store.json`：`models` 里的每一条都带 `provider` /
/// `api` / `baseUrl`（恢复缓存时要按 `provider` 过滤，`api` 决定走哪套线协议）。
fn seed_apisets(agent: &Path, models: &[(&str, &str)], checked_at: i64) {
    let defs: Vec<Value> = models
        .iter()
        .map(|(id, api)| {
            json!({
                "id": id,
                "name": id.to_uppercase(),
                "provider": "apisets",
                "api": api,
                "baseUrl": "https://coding.apisets.com",
                "reasoning": true,
                "input": ["text", "image"],
                "cost": { "input": 0, "output": 0, "cacheRead": 0, "cacheWrite": 0 },
                "contextWindow": 1_048_576,
                "maxTokens": 131_072,
            })
        })
        .collect();
    std::fs::write(
        agent.join("models-store.json"),
        json!({
            // pi 写的另一家：读的时候不能把它当成我们的
            "deepseek": { "models": [], "checkedAt": 1, "etag": "models.dev" },
            "apisets": {
                "models": defs,
                "checkedAt": checked_at,
                "etag": "apisets-models-api-v2",
            },
        })
        .to_string(),
    )
    .unwrap();
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0)
}

#[tokio::test]
async fn apisets_models_come_from_the_remote_catalog_cache() {
    // 对应真实 bug：设置 → 模型 → Coding（`apisets`）显示「该服务商还没有已知模型」，
    // 旁边还挂着 8 条 `No models match pattern "apisets/…"`。
    //
    // 根因是 toiler 只把 `apisets` 当「API Key 服务商」写进了内置表（`models: &[]`），
    // 却没实现 pi 的远端目录（缓存 `models-store.json` + 上游 `/v1/models`）。
    // 这里锁住三件事：缓存能读进来、目录能注入、白名单不再报假警告。
    let root = fixture_root("apisets-catalog");
    let agent = root.join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    seed_apisets(
        &agent,
        &[
            ("glm-5.3", "anthropic-messages"),
            ("gpt-6-sol", "openai-responses"),
        ],
        now_ms(),
    );
    std::fs::write(
        agent.join("auth.json"),
        r#"{"apisets":{"type":"api_key","key":"sk-test"}}"#,
    )
    .unwrap();
    std::fs::write(
        agent.join("settings.json"),
        r#"{"enabledModels":["apisets/glm-5.3","apisets/gpt-6-sol"]}"#,
    )
    .unwrap();

    let state = state_with_agent_dir(&root, &root, &agent);
    assert!(state.attach_apisets(), "有缓存 + 有 key 时应当注入目录");
    // 幂等，且刷新后旧清单要被替换而不是叠加
    assert!(state.attach_apisets());

    let catalog = state.catalog();
    let entries: Vec<&toiler_server::catalog::ModelEntry> = catalog
        .entries
        .iter()
        .filter(|entry| entry.provider == "apisets")
        .collect();
    assert_eq!(entries.len(), 2, "两次注入不能变成 4 条：{entries:?}");
    // 两套协议各自一个 api，不能都落成同一个
    let apis: Vec<&str> = entries.iter().map(|entry| entry.api.as_str()).collect();
    assert!(apis.contains(&"anthropic-messages"));
    assert!(apis.contains(&"openai-responses"));
    assert_eq!(
        catalog
            .models
            .iter()
            .filter(|model| model.provider.as_str() == "apisets")
            .count(),
        2
    );
    assert!(catalog.providers.iter().any(|p| p.id() == "apisets"));

    // 设置页那个「模型选择列表」：现在应当列出 2 个且都能勾
    let body = get(
        routes::router(state.clone()),
        "/api/models-config/enabled?provider=apisets",
    )
    .await
    .json();
    let models = body["models"].as_array().expect("models 必须是数组");
    assert_eq!(models.len(), 2, "{body}");
    // 显示名取目录里的（pi 用 model.name），不是 id
    assert!(
        models
            .iter()
            .any(|row| row["name"] == "GLM-5.3" || row["name"] == "GPT-6-SOL"),
        "面板上的显示名应当来自目录：{body}"
    );
    assert_eq!(body["refreshing"], false, "有缓存时不该再说「正在拉」");
    assert_eq!(
        body["warnings"].as_array().map(Vec::len),
        Some(0),
        "白名单里的 apisets/* 现在都能匹配上，不该再有 no-match 警告：{body}"
    );
    assert!(
        models.iter().all(|row| row["selected"] == true),
        "enabledModels 里的两条都该是勾上的：{body}"
    );

    // 卡片上的「N models」也不能还是 0
    let listing = get(routes::router(state.clone()), "/api/auth/all-providers")
        .await
        .json();
    let card = listing["providers"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["id"] == "apisets")
        .expect("apisets 卡片");
    assert_eq!(card["displayName"], "Coding");
    assert_eq!(card["modelCount"], 2, "{card}");

    // 删掉 API Key → 模型不该再挂在目录里（不然模型下拉里会有发不出去的模型）
    let reply = call(
        routes::router(state.clone()),
        "DELETE",
        "/api/auth/api-key/apisets",
        None,
        &[],
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert!(
        state
            .catalog()
            .entries
            .iter()
            .all(|entry| entry.provider != "apisets"),
        "key 没了，目录里的 apisets 模型也该没"
    );
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn apisets_without_key_or_cache_stays_empty_instead_of_inventing_models() {
    // 没 key：既不能注入目录，也不能联网（`spawn_apisets_refresh` 直接放弃）。
    // 设置页这时候显示「该服务商还没有已知模型」是**对的** —— 用户要先去填 key。
    let root = fixture_root("apisets-empty");
    let agent = root.join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    seed_apisets(&agent, &[("glm-5.3", "anthropic-messages")], now_ms());
    // 只有缓存、没有 auth.json
    let state = state_with_agent_dir(&root, &root, &agent);
    assert!(!state.attach_apisets(), "没 key 时不该注入");
    assert!(!state.spawn_apisets_refresh(), "没 key 时不该发网络请求");

    let body = get(
        routes::router(state.clone()),
        "/api/models-config/enabled?provider=apisets",
    )
    .await
    .json();
    assert_eq!(body["models"].as_array().map(Vec::len), Some(0), "{body}");
    // 前端靠 `refreshing` 决定要不要自动重试（`EnabledModelsPicker` 的 1.5s ×2）
    assert_eq!(body["refreshing"], true, "{body}");
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn apisets_cache_from_an_older_etag_is_ignored() {
    // pi 的常量是 `apisets-models-api-v2`，对不上就整份作废（v1 只有 chat 之外的
    // 半截数据）。这里即使有 key，也不能把旧格式的条目当成目录。
    let root = fixture_root("apisets-etag");
    let agent = root.join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    std::fs::write(
        agent.join("models-store.json"),
        json!({
            "apisets": {
                "models": [{ "id": "glm-5.3", "provider": "apisets", "api": "anthropic-messages" }],
                "checkedAt": now_ms(),
                "etag": "apisets-models-api-v1",
            }
        })
        .to_string(),
    )
    .unwrap();
    std::fs::write(
        agent.join("auth.json"),
        r#"{"apisets":{"type":"api_key","key":"sk-test"}}"#,
    )
    .unwrap();

    let state = state_with_agent_dir(&root, &root, &agent);
    assert!(!state.attach_apisets(), "旧 etag 的缓存必须整份作废");
    assert!(state
        .catalog()
        .entries
        .iter()
        .all(|entry| entry.provider != "apisets"));
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn apisets_yields_to_a_user_defined_models_json_provider() {
    // 用户自己在 `models.json` 里写了 `apisets`（指向自己的代理）时，内置目录不能
    // 插手 —— 与 `qoder-cn` 同一条规则。
    let root = fixture_root("apisets-override");
    let agent = root.join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    seed_apisets(&agent, &[("glm-5.3", "anthropic-messages")], now_ms());
    std::fs::write(
        agent.join("auth.json"),
        r#"{"apisets":{"type":"api_key","key":"sk-test"}}"#,
    )
    .unwrap();
    std::fs::write(
        agent.join("models.json"),
        r#"{"providers":{"apisets":{"api":"anthropic-messages","baseUrl":"https://my-proxy.test","apiKey":"k","models":[{"id":"glm-5.3"}]}}}"#,
    )
    .unwrap();

    let state = state_with_agent_dir(&root, &root, &agent);
    assert!(
        !state.attach_apisets(),
        "用户自己定义了同名 provider 时不注入"
    );
    assert!(!state.warm_apisets_catalog(), "也不该擅自联网");
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn models_config_enabled_warnings_are_strings() {
    // 对应设置面板的模型页（`ModelSettings`）对 `warnings` 的渲染：pi 的
    // `/api/models-config/enabled` 里取的是 `resolveModelScopeWithDiagnostics`
    // 的 `diagnostics.map(d => d.message)`，即 **string[]**，前端逐条当文本插进 JSX。
    // 返回 `{type,code,message,pattern}` 对象时 React 抛 #31
    // （Objects are not valid as a React child），整个设置页落到
    // “This page couldn't load” 兜底页 —— 真实用户看到的就是这一页。
    let root = fixture_root("models-enabled");
    let agent = root.join("agent");
    std::fs::create_dir_all(&agent).unwrap();
    std::fs::write(
        agent.join("models.json"),
        r#"{"providers":{
            "OpenAI":{"api":"openai-completions","baseUrl":"https://a.example.test/v1","apiKey":"k","models":[{"id":"gpt-5.4"}]},
            "other":{"api":"openai-completions","baseUrl":"https://b.example.test/v1","apiKey":"k","models":[{"id":"gpt-5.4"}]}
        }}"#,
    )
    .unwrap();
    // 一条匹配不上（no-match），一条不带 provider 却命中两个 provider（ambiguous）。
    std::fs::write(
        agent.join("settings.json"),
        r#"{"enabledModels":["ghost/nope","gpt-5.4"]}"#,
    )
    .unwrap();

    let body = get(
        app_with_agent_dir(&root, &root, Some(&agent)),
        "/api/models-config/enabled?provider=OpenAI",
    )
    .await
    .json();
    assert_eq!(body["provider"], "OpenAI");
    let warnings = body["warnings"].as_array().expect("warnings 必须是数组");
    assert_eq!(
        warnings.len(),
        2,
        "应当有 no-match 与 ambiguous 各一条：{body}"
    );
    for warning in warnings {
        assert!(
            warning.is_string(),
            "warnings 元素必须是字符串，前端会直接当文本渲染：{warning}"
        );
    }
    let texts: Vec<&str> = warnings.iter().filter_map(|w| w.as_str()).collect();
    assert!(
        texts.iter().any(|t| t.contains("ghost/nope")),
        "缺少 no-match 文案：{body}"
    );
    assert!(
        texts.iter().any(|t| t.contains("several providers")),
        "缺少 ambiguous 文案：{body}"
    );
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn thinking_levels_match_pi_semantics() {
    // 直接锁住 pi 的 `getSupportedThinkingLevels` 三条规则，避免以后有人
    // 换成 rpi 的 `supported_thinking_levels()`：那个函数对非推理模型也会
    // 返回 off/minimal/low/medium/high，前端会在不支持推理的模型上显示出
    // 推理强度菜单。
    use rpi_ai::{Api, Model, ThinkingLevel};
    use toiler_server::catalog::supported_thinking_levels;

    let mut model = Model::new("m", "M", Api::OpenaiCompletions, "p", "http://x");
    model.reasoning = false;
    assert_eq!(supported_thinking_levels(&model), vec!["off"]);

    model.reasoning = true;
    assert_eq!(
        supported_thinking_levels(&model),
        vec!["off", "minimal", "low", "medium", "high"],
        "缺省不给 xhigh/max"
    );

    // `null` = 显式不支持
    model.thinking_level_map = Some(BTreeMap::from([
        (ThinkingLevel::Minimal, None),
        (ThinkingLevel::Medium, None),
    ]));
    assert_eq!(
        supported_thinking_levels(&model),
        vec!["off", "low", "high"]
    );

    // `max` 映射到非 null 才算支持
    model.thinking_level_map = Some(BTreeMap::from([(
        ThinkingLevel::Max,
        Some("max".to_string()),
    )]));
    assert_eq!(
        supported_thinking_levels(&model),
        vec!["off", "minimal", "low", "medium", "high", "max"]
    );
}

#[tokio::test]
async fn agent_state_for_unknown_session_reports_not_running() {
    let root = fixture_root("agentstate");
    let body = get(app(&root, &root), "/api/agent/nope").await.json();
    assert_eq!(body["running"], false, "{body}");
    std::fs::remove_dir_all(&root).ok();
}

#[tokio::test]
async fn agent_running_lists_both_collections() {
    let root = fixture_root("agentrunning");
    let body = get(app(&root, &root), "/api/agent/running").await.json();
    assert!(body["runningSessionIds"].is_array());
    assert!(body["pendingUiSessionIds"].is_array());
    std::fs::remove_dir_all(&root).ok();
}

/// 带两个可用模型的 Router。`set_model` 要能通过 `catalog.model_for` 查到目标。
fn app_with_two_models(sessions_root: &Path, cwd: &Path, agent_dir: &Path) -> axum::Router {
    let catalog = ModelCatalog::from_config(
        json!({
            "providers": {
                "first": {
                    "api": "openai-completions",
                    "baseUrl": "https://first.example.test/v1",
                    "apiKey": "test-key",
                    "models": [{ "id": "model-a" }]
                },
                "second": {
                    "api": "openai-completions",
                    "baseUrl": "https://second.example.test/v1",
                    "apiKey": "test-key",
                    "models": [{ "id": "model-b", "reasoning": true }]
                }
            }
        }),
        None,
    )
    .unwrap();
    let state = AppState::with_cwd(sessions_root, catalog, cwd)
        .with_binding("127.0.0.1", 30141)
        .with_stores(
            toiler_server::auth::AuthStore::new(agent_dir.join("auth.json")),
            toiler_server::models_json::ModelsFile::at(agent_dir.join("models.json")),
            toiler_server::settings::SettingsFile::at(agent_dir.join("settings.json")),
            toiler_server::projects::ProjectStore::at(agent_dir.join("work.sqlite")),
            toiler_server::trust::TrustStore::at(agent_dir.join("trust.json")),
        );
    routes::router(state)
}

/// 草稿的「系统提示词」预览只读，且使用与首轮运行完全一致的工具预设和语言。
#[tokio::test]
async fn draft_prompt_preview_does_not_create_a_session() {
    let base = fixture_root("draft-preview");
    let root = base.join("sessions");
    let project = base.canonicalize().unwrap();
    let router = app_with_two_models(&root, &project, &base);
    let preferences = json!({"cwd": project, "uiLocale": "zh-CN", "toolNames": ["bash", "read"]});
    let preview = call(
        router.clone(),
        "POST",
        "/api/agent/draft/system-prompt",
        Some(&preferences.to_string()),
        &[],
    )
    .await;
    assert_eq!(preview.status, StatusCode::OK, "{}", preview.text());
    let mut chat = preferences.clone();
    chat["chatMode"] = json!(true);
    let chat_preview = call(
        router.clone(),
        "POST",
        "/api/agent/draft/system-prompt",
        Some(&chat.to_string()),
        &[],
    )
    .await;
    assert_eq!(chat_preview.json()["systemPrompt"], "");
    assert!(!root.exists());
    assert!(!base.join("work.sqlite").exists());
    assert!(!base.join("settings.json").exists());

    let mut ensure = preferences;
    ensure["type"] = json!("ensure_session");
    let created = call(
        router.clone(),
        "POST",
        "/api/agent/new",
        Some(&ensure.to_string()),
        &[],
    )
    .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    let created = created.json();
    let sid = created["sessionId"].as_str().unwrap();
    let state = call(
        router,
        "POST",
        &format!("/api/agent/{sid}"),
        Some(r#"{"type":"get_state"}"#),
        &[],
    )
    .await;
    let prompt = preview.json()["systemPrompt"].clone();
    let preview_text = prompt.as_str().unwrap();
    assert!(preview_text.starts_with("<role>\n"));
    assert!(preview_text.contains("始终使用简体中文回复，除非用户明确要求其他语言。\n</role>"));
    assert!(preview_text.contains("<tools>"));
    assert_eq!(state.json()["data"]["systemPrompt"], prompt);
    std::fs::remove_dir_all(base).unwrap();
}

/// 首条消息写入后续用普通列表请求即可看到，不依赖手动刷新或上游模型回复。
#[tokio::test]
async fn first_message_publishes_a_previously_hidden_session() {
    let base = fixture_root("draft-publish");
    let root = base.join("sessions");
    let project = base.canonicalize().unwrap();
    // 只需验证 user 消息落盘，不请求真实供应商。
    std::fs::write(base.join("models.json"), r#"{"providers":{"local":{"api":"openai-completions","apiKey":"test-key","baseUrl":"http://127.0.0.1:1/v1","models":[{"id":"test"}]}}}"#).unwrap();
    let router = app_with_models_from_agent_dir(&root, &project, &base);
    let body = json!({"cwd": project, "type": "ensure_session", "thinkingLevel": "high"});
    let created = call(
        router.clone(),
        "POST",
        "/api/agent/new",
        Some(&body.to_string()),
        &[],
    )
    .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    let created = created.json();
    let sid = created["sessionId"].as_str().unwrap();
    assert_eq!(
        get(router.clone(), "/api/sessions").await.json()["sessions"],
        json!([])
    );

    let uri = format!("/api/agent/{sid}");
    let request = Request::builder()
        .uri(format!("{uri}/events"))
        .header("host", "127.0.0.1:30141")
        .body(Body::empty())
        .unwrap();
    let sse = router.clone().oneshot(request).await.unwrap();
    assert_eq!(sse.status(), StatusCode::OK);
    let mut events = sse.into_body();
    let prompt = call(
        router.clone(),
        "POST",
        &uri,
        Some(r#"{"type":"prompt","message":"首条消息"}"#),
        &[],
    )
    .await;
    assert_eq!(prompt.json()["data"]["accepted"], true);

    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while let Some(frame) = events.frame().await {
            if let Ok(data) = frame.unwrap().into_data() {
                if String::from_utf8_lossy(&data).contains("session_published") {
                    return;
                }
            }
        }
        panic!("流结束前未收到首条消息落盘通知");
    })
    .await
    .expect("首条消息未发布");
    let listed = get(router.clone(), "/api/sessions").await.json();
    assert_eq!(listed["sessions"][0]["id"], sid);
    assert_eq!(listed["sessions"][0]["firstMessage"], "首条消息");
    call(router, "POST", &uri, Some(r#"{"type":"abort"}"#), &[]).await;
    std::fs::remove_dir_all(base).unwrap();
}

/// 输入框推理级别选择与 `/api/agent/new`：最近选择在重启后恢复，
/// 同时保证会话状态、v3 条目和后续默认值一致，不访问真实配置。
#[tokio::test]
async fn thinking_level_remembers_selection_and_restores_session_history() {
    let root = fixture_root("recent-thinking");
    let agent_dir = fixture_root("recent-thinking-agent");
    let project = fixture_root("recent-thinking-project");
    let router = app_with_two_models(&root, &project, &agent_dir);
    let body = json!({"cwd": project, "type": "ensure_session", "provider":"second", "modelId":"model-b", "thinkingLevel":"high"}).to_string();
    let created = call(router.clone(), "POST", "/api/agent/new", Some(&body), &[]).await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    let created = created.json();
    assert_eq!(created["thinkingLevel"], "high");
    let sid = created["sessionId"].as_str().unwrap();
    let detail = get(router.clone(), &format!("/api/sessions/{sid}"))
        .await
        .json();
    assert_eq!(detail["context"]["thinkingLevel"], "high", "{detail}");
    let models = get(router.clone(), "/api/models").await.json();
    assert_eq!(models["defaultThinkingLevel"], "high");

    let url = format!("/api/agent/{sid}");
    let switched = call(
        router.clone(),
        "POST",
        &url,
        Some(r#"{"type":"set_thinking_level","level":"low"}"#),
        &[],
    )
    .await;
    assert_eq!(switched.status, StatusCode::OK, "{}", switched.text());
    assert_eq!(switched.json()["data"]["thinkingLevel"], "low");
    let invalid = call(
        router.clone(),
        "POST",
        &url,
        Some(r#"{"type":"set_thinking_level","level":"invalid"}"#),
        &[],
    )
    .await;
    assert_eq!(invalid.status, StatusCode::INTERNAL_SERVER_ERROR);
    let models = get(router, "/api/models").await.json();
    assert_eq!(models["defaultThinkingLevel"], "low");

    // 服务重启后缺省新会话采用最近级别，历史会话仍保留自己的级别。
    let router = app_with_two_models(&root, &project, &agent_dir);
    let body = json!({"cwd":project, "type":"ensure_session"}).to_string();
    let next = call(router.clone(), "POST", "/api/agent/new", Some(&body), &[]).await;
    assert_eq!(next.status, StatusCode::OK, "{}", next.text());
    assert_eq!(next.json()["thinkingLevel"], "low");
    let off = call(
        router.clone(),
        "POST",
        &url,
        Some(r#"{"type":"set_thinking_level","level":"off"}"#),
        &[],
    )
    .await;
    assert_eq!(off.status, StatusCode::OK, "{}", off.text());
    let router = app_with_two_models(&root, &project, &agent_dir);
    let reopened = call(
        router.clone(),
        "POST",
        &url,
        Some(r#"{"type":"get_state"}"#),
        &[],
    )
    .await
    .json();
    assert_eq!(reopened["data"]["thinkingLevel"], "off");
    // `auto` 是已删除的界面档位（与 `off` 运行时等价），旧客户端发过来时按默认档位
    // `medium` 生效，`settings.json` 里也不再出现 `auto`。
    let auto = call(
        router.clone(),
        "POST",
        &url,
        Some(r#"{"type":"set_thinking_level","level":"auto"}"#),
        &[],
    )
    .await;
    assert_eq!(auto.status, StatusCode::OK, "{}", auto.text());
    assert_eq!(auto.json()["data"]["thinkingLevel"], "medium");
    assert_eq!(
        get(router, "/api/models").await.json()["defaultThinkingLevel"],
        "medium"
    );

    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
    std::fs::remove_dir_all(&project).ok();
}

/// 新会话恢复偏好时，不支持推理的模型只对当前会话回退，不清掉偏好。
#[tokio::test]
async fn thinking_level_falls_back_for_unsupported_models_without_losing_preference() {
    let root = fixture_root("thinking-fallback");
    let agent_dir = fixture_root("thinking-fallback-agent");
    let project = fixture_root("thinking-fallback-project");
    let router = app_with_two_models(&root, &project, &agent_dir);
    let body = json!({"cwd":project,"type":"ensure_session","provider":"first","modelId":"model-a","thinkingLevel":"high"}).to_string();
    let created = call(router.clone(), "POST", "/api/agent/new", Some(&body), &[]).await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    assert_eq!(created.json()["thinkingLevel"], "off");
    assert_eq!(
        get(router.clone(), "/api/models").await.json()["defaultThinkingLevel"],
        "high"
    );
    let body =
        json!({"cwd":project,"type":"ensure_session","provider":"second","modelId":"model-b"})
            .to_string();
    let next = call(router, "POST", "/api/agent/new", Some(&body), &[]).await;
    assert_eq!(next.status, StatusCode::OK, "{}", next.text());
    assert_eq!(next.json()["thinkingLevel"], "high");
    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
    std::fs::remove_dir_all(&project).ok();
}

/// `ModelPicker` 在**已有会话**里切模型 → `POST /api/agent/{id} {"type":"set_model"}`。
///
/// 这条命令以前没实现，落到 `send` 的兜底分支报「不支持的 agent 命令：set_model」。
/// 新会话（草稿）那条前端路径把错误吞进 `console.error`，所以只有「会话中切换」
/// 会弹红色提示 —— 这正是用户报的必现条件。
#[tokio::test]
async fn set_model_on_existing_session_persists_model_change() {
    let root = fixture_root("setmodel");
    let agent_dir = fixture_root("setmodel-agent");
    let path = write_session(&root, &[]);
    let cwd = Path::new("/tmp/demo");
    let router = app_with_two_models(&root, cwd, &agent_dir);

    let reply = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"set_model","provider":"second","modelId":"model-b"}"#),
        &[],
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    assert_eq!(body["success"], true, "{body}");
    assert_eq!(body["data"]["id"], "model-b", "{body}");
    assert_eq!(body["data"]["provider"], "second", "{body}");

    // 前端切完立刻 `loadSession` 读 `/api/sessions/{id}`，`context.model` 必须
    // 已经是新模型（只改内存、不落 model_change 的话这里会弹回旧值）。
    let session = get(router.clone(), "/api/sessions/sess-a").await.json();
    assert_eq!(
        session["context"]["model"]["provider"], "second",
        "{session}"
    );
    assert_eq!(
        session["context"]["model"]["modelId"], "model-b",
        "{session}"
    );

    // `GET /api/agent/{id}` 只在流式中回 `state`（pi 的契约），所以模型是否生效
    // 看上面 `/api/sessions` 的 `context.model`。

    // 会话文件尾部追加 `model_change`：前端切完 loadSession 读的就是它，
    // 不写的话界面会弹回旧模型。
    let text = std::fs::read_to_string(&path).unwrap();
    let last = text.lines().last().expect("会话文件不该是空的");
    let entry: Value = serde_json::from_str(last).unwrap();
    assert_eq!(entry["type"], "model_change", "{entry}");
    assert_eq!(entry["provider"], "second", "{entry}");
    assert_eq!(entry["modelId"], "model-b", "{entry}");

    // 查不到的模型：pi 抛 `Model not found: p/m` → 500 + error
    let missing = call(
        app_with_two_models(&root, cwd, &agent_dir),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"set_model","provider":"ghost","modelId":"nope"}"#),
        &[],
    )
    .await;
    assert_eq!(missing.status, StatusCode::INTERNAL_SERVER_ERROR);
    assert!(
        missing.json()["error"]
            .as_str()
            .unwrap_or_default()
            .contains("Model not found"),
        "{}",
        missing.text()
    );

    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
}

/// 消息上的「从此处编辑」→ `POST /api/agent/{id} {"type":"navigate_tree"}`。
///
/// 这条命令以前没实现，落到 `send` 的兜底分支报「不支持的 agent 命令：
/// navigate_tree」；前端 `handleEditFromHere` 把 500 吞进 `console.error` 后
/// 返回 false —— 按钮点了完全没反应，消息内容也不会回填到编辑器。
///
/// 拿到返回值后前端一定接着 `loadContext(sid, leafId)`（`?leafId=…`），
/// 所以「叶子挪到位 + context 截止到那条消息」才算完整可用。
#[tokio::test]
async fn navigate_tree_moves_leaf_and_truncates_context() {
    let root = fixture_root("navigatetree");
    let agent_dir = fixture_root("navigatetree-agent");
    let cwd = Path::new("/tmp/demo");
    write_session(
        &root,
        &[
            r#"{"type":"message","id":"m0","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"第一个问题"}],"timestamp":1794292905000}}"#,
            r#"{"type":"message","id":"m1","parentId":"m0","timestamp":"2026-11-10T06:41:46.000Z","message":{"role":"assistant","content":[{"type":"text","text":"第一个答案"}],"api":"openai-responses","provider":"qoder","model":"x","usage":{"input":1,"output":1,"cacheRead":0,"cacheWrite":0,"reasoning":0,"totalTokens":2,"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}},"stopReason":"stop","timestamp":1794292906000}}"#,
            r#"{"type":"message","id":"m2","parentId":"m1","timestamp":"2026-11-10T06:41:47.000Z","message":{"role":"user","content":[{"type":"text","text":"第二个问题"}],"timestamp":1794292907000}}"#,
            r#"{"type":"message","id":"m3","parentId":"m2","timestamp":"2026-11-10T06:41:48.000Z","message":{"role":"assistant","content":[{"type":"text","text":"第二个答案"}],"api":"openai-responses","provider":"qoder","model":"x","usage":{"input":1,"output":1,"cacheRead":0,"cacheWrite":0,"reasoning":0,"totalTokens":2,"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}},"stopReason":"stop","timestamp":1794292908000}}"#,
        ],
    );
    let router = app_with_two_models(&root, cwd, &agent_dir);

    // 没有 leafId 时取文件尾部：四条全在
    let full = get(router.clone(), "/api/sessions/sess-a/context")
        .await
        .json();
    assert_eq!(
        full["context"]["messages"].as_array().unwrap().len(),
        4,
        "{full}"
    );

    let reply = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"navigate_tree","targetId":"m2"}"#),
        &[],
    )
    .await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();
    assert_eq!(body["success"], true, "{body}");
    assert_eq!(body["data"]["cancelled"], false, "{body}");
    assert_eq!(body["data"]["leafId"], "m2", "{body}");

    // `loadContext(sid, leafId)`：编辑区要能取回被编辑的那条消息，
    // 上下文得截止到它（含），后面的回答不能再被带进下一轮
    let after = get(
        router.clone(),
        "/api/sessions/sess-a/context?leafId=m2&deferThinking=1&deferMedia=1",
    )
    .await
    .json();
    let messages = after["context"]["messages"].as_array().unwrap();
    assert_eq!(messages.len(), 3, "{after}");
    assert_eq!(messages.last().unwrap()["role"], "user", "{after}");
    assert_eq!(
        messages.last().unwrap()["content"][0]["text"],
        "第二个问题",
        "{after}"
    );
    assert_eq!(after["paging"]["totalMessages"], 3, "{after}");

    // 「从此处编辑」真正要的是：接下来的一条新条目成为 m2 的**子节点**，
    // 即一条新分支，而不是接在 m3 后面。`set_model` 是纯本地写盘的 lane
    // 追加，用它看 parentId 最直接（不用真的发 prompt 打模型）。
    let retarget = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"navigate_tree","targetId":"m2"}"#),
        &[],
    )
    .await;
    assert_eq!(retarget.status, StatusCode::OK, "{}", retarget.text());
    let switched = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"set_model","provider":"second","modelId":"model-b"}"#),
        &[],
    )
    .await;
    assert_eq!(switched.status, StatusCode::OK, "{}", switched.text());
    let text =
        std::fs::read_to_string(root.join("--tmp-demo--/2026-11-10T06-41-44-431Z_sess-a.jsonl"))
            .unwrap();
    let last: Value = serde_json::from_str(text.lines().next_back().unwrap()).unwrap();
    assert_eq!(last["type"], "model_change", "{last}");
    assert_eq!(
        last["parentId"], "m2",
        "新条目得挂在被编辑的消息下，否则就不是分支：{last}"
    );

    // 同一个活会话再挪一次（消息树点节点 / 分支下拉切换叶子）：
    // 返回的 leafId 必须是**导航后**的叶子，不是上一次的
    let back = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"navigate_tree","targetId":"m0"}"#),
        &[],
    )
    .await;
    assert_eq!(back.status, StatusCode::OK, "{}", back.text());
    assert_eq!(back.json()["data"]["leafId"], "m0", "{}", back.text());

    // 不存在的条目：pi 抛 `Entry <id> not found` → 500
    let ghost = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"navigate_tree","targetId":"ghost"}"#),
        &[],
    )
    .await;
    assert_eq!(
        ghost.status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "{}",
        ghost.text()
    );

    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
}

#[tokio::test]
async fn unknown_api_paths_stay_json_404() {
    // 静态兜底不能把 `/api/*` 吞成 HTML —— 前端 `res.json()` 会炸。
    let root = fixture_root("unknownapi");
    let reply = get(app(&root, &root), "/api/does-not-exist").await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(
        reply
            .header("content-type")
            .and_then(|v| v.split(';').next()),
        Some("application/json"),
        "{}",
        reply.text()
    );
    std::fs::remove_dir_all(&root).ok();
}

// ============================================================================
// 5) 手机访问（会改进程环境，串行执行）
// ============================================================================

/// 手机相关的用例都要改 `TOILER_AGENT_DIR`（进程级），所以集中成一条用例，
/// 避免并行测试互相看到对方的 agent 目录。
#[tokio::test]
// 串行锁跨 await 持有是故意的：这些测试都在各自的 tokio runtime 线程上 block_on，
// 持锁方不会被别人的 lock() 卡住（不会被反过来等待），而 `TOILER_AGENT_DIR` 这类
// 进程级变量必须整段互斥。
#[allow(clippy::await_holding_lock)]
async fn mobile_access_and_pair_share_one_contract() {
    let _env = env_guard();
    let previous = std::env::var_os("TOILER_AGENT_DIR");
    let agent_dir = fixture_root("mobileagent");
    std::env::set_var("TOILER_AGENT_DIR", &agent_dir);
    let sessions = fixture_root("mobilesessions");
    let cwd = fixture_root("mobilecwd");

    // 初始：没有配置文件 → 一切关闭
    let access = get(app(&sessions, &cwd), "/api/mobile/access").await.json();
    assert_eq!(access["enabled"], false);
    assert_eq!(access["password"], Value::Null);
    assert_eq!(access["lanPort"], Value::Null);
    assert_eq!(access["minPasswordLength"], 8);
    assert_eq!(access["public"]["mode"], "quick");

    let pair = get(app(&sessions, &cwd), "/api/mobile/pair").await.json();
    assert_eq!(pair["url"], Value::Null);
    assert_eq!(pair["publicUrl"], Value::Null);
    for field in [
        "host",
        "port",
        "lanEnabled",
        "passwordRequired",
        "desktopShell",
        "reason",
        "publicState",
    ] {
        assert!(pair.get(field).is_some(), "pair 缺字段 {field}：{pair}");
    }

    // 弱密码被拒
    let weak = call(
        app(&sessions, &cwd),
        "PUT",
        "/api/mobile/access",
        Some(r#"{"enabled":true,"password":"123"}"#),
        &[],
    )
    .await;
    assert_eq!(weak.status, StatusCode::BAD_REQUEST);
    assert_eq!(weak.json()["code"], "too-short");

    // 开局域网但没密码被拒
    let no_password = call(
        app(&sessions, &cwd),
        "PUT",
        "/api/mobile/access",
        Some(r#"{"enabled":true}"#),
        &[],
    )
    .await;
    assert_eq!(no_password.status, StatusCode::BAD_REQUEST);
    assert_eq!(no_password.json()["code"], "password-required");

    // 正常保存
    let saved = call(
        app(&sessions, &cwd),
        "PUT",
        "/api/mobile/access",
        Some(r#"{"enabled":true,"password":"12345678"}"#),
        &[],
    )
    .await;
    assert_eq!(saved.status, StatusCode::OK, "{}", saved.text());
    let saved_body = saved.json();
    assert_eq!(saved_body["saved"], true);
    assert_eq!(saved_body["password"], "12345678");

    // 落盘文件必须是 0600（里面有密码）
    let configs = agent_dir.join("configs");
    let config = configs.join("desktop-access.json");
    assert!(
        config.exists(),
        "配置应写到 <toilerHome>/configs/，实际找的是 {}",
        config.display()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&config).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600, "配置里有密码，必须只给属主读");
    }

    // 代理回写端口后，配对地址会用它（而不是回环端口）
    let runtime = configs.join("desktop-access.runtime.json");
    let own_pid = std::process::id();
    std::fs::write(
        &runtime,
        format!(r#"{{"lanPort":30142,"ownerPid":{own_pid}}}"#),
    )
    .unwrap();
    std::env::set_var("PI_WEB_SHELL_PID", own_pid.to_string());
    let paired = get(
        app(&sessions, &cwd),
        &format!(
            "/api/mobile/pair?session={}",
            "01a1c511-ef4b-7516-b8ed-33bd756700bc"
        ),
    )
    .await
    .json();
    let url = paired["url"].as_str().unwrap_or_default();
    assert!(url.contains(":30142/m?session="), "{paired}");
    assert_eq!(paired["reason"], "ok");
    std::env::remove_var("PI_WEB_SHELL_PID");

    // named 模式 + 非法域名被拒
    let bad_host = call(
        app(&sessions, &cwd),
        "PUT",
        "/api/mobile/access",
        Some(r#"{"enabled":true,"public":{"enabled":true,"mode":"named","hostname":"not a domain"}}"#),
        &[],
    )
    .await;
    assert_eq!(bad_host.status, StatusCode::BAD_REQUEST);
    assert_eq!(bad_host.json()["code"], "invalid-hostname");

    // named 模式 + Unicode 域名：落盘成 punycode，展示回 Unicode
    let named = call(
        app(&sessions, &cwd),
        "PUT",
        "/api/mobile/access",
        Some(r#"{"enabled":true,"public":{"enabled":true,"mode":"named","hostname":"π.works"}}"#),
        &[],
    )
    .await;
    assert_eq!(named.status, StatusCode::OK, "{}", named.text());
    let named_body = named.json();
    assert_eq!(named_body["public"]["hostname"], "xn--1xa.works");
    assert_eq!(named_body["public"]["mode"], "named");
    assert_eq!(named_body["publicHostnameDisplay"], "π.works");

    // 隧道跑起来后 publicUrl 用 Unicode 域名
    std::fs::write(
        configs.join("desktop-access.tunnel.json"),
        r#"{"state":"running","mode":"named","url":null,"hostname":"xn--1xa.works","pid":1,
            "restarts":0,"lastError":null,"logTail":[],"updatedAtMs":1}"#,
    )
    .unwrap();
    let with_public = get(app(&sessions, &cwd), "/api/mobile/pair").await.json();
    assert_eq!(with_public["publicState"], "running");
    assert_eq!(
        with_public["publicUrl"], "https://π.works/m",
        "{with_public}"
    );

    // 恢复环境，别影响别的测试
    match previous {
        Some(value) => std::env::set_var("TOILER_AGENT_DIR", value),
        None => std::env::remove_var("TOILER_AGENT_DIR"),
    }
    std::fs::remove_dir_all(&agent_dir).ok();
    std::fs::remove_dir_all(&sessions).ok();
    std::fs::remove_dir_all(&cwd).ok();
}

// ============================================================================
// 6) 历史会话全量回归
// ============================================================================

/// 把本机 `~/.pi/agent/sessions` 里**每一个**会话都过一遍 detail，
/// 确认「全部可见可续聊」这条验收标准不是抽样结论。
///
/// 560 个真实会话逐条串行请求太慢（每个都要重扫全部会话才能建立 parentSessionId
/// 索引），所以这里直接用会话层的 `SessionList`：`/api/sessions/{id}` 的实现就是
/// 它 + `session_view`，绕过 HTTP 不损失覆盖。
///
/// 没有真实会话（CI）时自动跳过：断言的是「扫描能跑完」，不是「一定有 N 个」。
///
/// 标记 `#[ignore]`：560 个真实会话要跑 80 秒左右，不适合放进每次 `cargo test`。
/// 手动跑：`cargo test -p toiler-server --test regression -- --ignored --nocapture`
#[tokio::test]
#[ignore = "需要真实的 ~/.pi/agent/sessions，且全量扫描约 80s"]
async fn every_real_pi_session_loads() {
    let _ = tracing_subscriber::fmt().try_init();
    let Ok(home) = std::env::var("HOME") else {
        return;
    };
    let root = PathBuf::from(home).join(".pi/agent/sessions");
    if !root.is_dir() {
        eprintln!("跳过：{} 不存在", root.display());
        return;
    }

    let catalog = ModelCatalog::from_config(json!({ "providers": {} }), None).unwrap();
    let state = AppState::with_cwd(&root, catalog, &root);
    let listed = state.sessions().list(false);
    if listed.is_empty() {
        eprintln!("跳过：没有会话文件");
        return;
    }

    let mut failures: Vec<String> = Vec::new();
    let mut entry_total = 0usize;
    let mut message_total = 0usize;

    for item in &listed {
        let Some(id) = item["id"].as_str() else {
            failures.push(format!("列表项缺 id：{item}"));
            continue;
        };
        let Some(session) = state.sessions().session(id) else {
            failures.push(format!("{id}：读不出会话"));
            continue;
        };
        entry_total += session.entries.len();
        message_total += session.message_count();

        // 详情页的三块结构：tree / context / paging（与 GET /api/sessions/{id}
        // 走同一批 session_view 函数，所以这里等价于打一遍那条接口）。
        let labels = session.labels();
        let tree = toiler_server::session_view::tree_projection(
            &toiler_server::session_view::build_tree(&session.entries, &labels),
        );
        if tree.as_array().map(Vec::is_empty).unwrap_or(true) {
            failures.push(format!("{id} 没有 tree"));
        }

        let view = toiler_server::session_view::context_view(&session.entries, None);
        if session.message_count() > 0 && view.messages.is_empty() {
            failures.push(format!(
                "{id} 有 {} 条消息但 context 为空",
                session.message_count()
            ));
        }

        // 前端读 `toolName` / `toolCallId` / `input`。不归一化就整页白屏，
        // 所以这一条必须对每个会话都成立（不是抽样）。
        for message in &view.messages {
            if message.get("role").and_then(serde_json::Value::as_str) == Some("system") {
                failures.push(format!("{id} 的 context 里出现了 system 消息"));
                break;
            }
            if message.get("role").and_then(serde_json::Value::as_str) != Some("assistant") {
                continue;
            }
            let Some(blocks) = message.get("content").and_then(serde_json::Value::as_array) else {
                continue;
            };
            let broken = blocks.iter().any(|block| {
                block.get("type").and_then(serde_json::Value::as_str) == Some("toolCall")
                    && (block
                        .get("toolName")
                        .and_then(serde_json::Value::as_str)
                        .is_none()
                        || block
                            .get("toolCallId")
                            .and_then(serde_json::Value::as_str)
                            .is_none()
                        || block.get("input").map(|v| v.is_object()) != Some(true))
            });
            if broken {
                failures.push(format!("{id} 的 toolCall 块没有归一化成 toolName/input"));
                break;
            }
        }
        if view.messages.len() > view.entry_ids.len() {
            failures.push(format!("{id} 的 messages 比 entryIds 多，分页会错位"));
        }

        let leaf = toiler_server::session_view::leaf_id(&session.entries);
        if leaf.is_none() && session.message_count() > 0 {
            failures.push(format!("{id} 有消息但没有 leafId（续聊会没有锚点）"));
        }

        // 分页：默认 120 条，起点不能越界
        let page = toiler_server::session_view::page_tail(&view.messages, None);
        if page.end > view.messages.len() || page.start > page.end {
            failures.push(format!(
                "{id} 分页越界：start={} end={} len={}",
                page.start,
                page.end,
                view.messages.len()
            ));
        }

        // 元数据：侧边栏要 `info`，缺了那一行就渲染不出来
        if item["name"].is_null()
            && item["firstMessage"].as_str().unwrap_or("").is_empty()
            && session.message_count() > 0
        {
            failures.push(format!("{id} 既没有名字也没有首条消息"));
        }
    }

    assert!(
        failures.is_empty(),
        "{} / {} 个会话读取失败：\n{}",
        failures.len(),
        listed.len(),
        failures
            .iter()
            .take(20)
            .cloned()
            .collect::<Vec<_>>()
            .join("\n")
    );
    eprintln!(
        "回归通过：{} 个会话、{} 条条目、{} 条消息",
        listed.len(),
        entry_total,
        message_total
    );
}

/// 项目根/分支探测：真实 git 仓库才能验证，所以只在当前仓库上跑。
#[tokio::test]
async fn real_project_root_is_detected_for_a_git_checkout() {
    let Ok(manifest) = std::env::var("CARGO_MANIFEST_DIR") else {
        return;
    };
    // CARGO_MANIFEST_DIR 指向 crates/toiler-server，仓库根在两级之上
    let repo = Path::new(&manifest)
        .parent()
        .and_then(Path::parent)
        .map(Path::to_path_buf);
    let Some(repo) = repo.filter(|path| path.join(".git").exists()) else {
        eprintln!("跳过：{manifest} 之上没有 .git");
        return;
    };

    let body = get(app(&repo, &repo), "/api/sessions").await.json();
    assert!(body["sessions"].is_array());

    // git/status 也要能读（前端文件面板用它画状态标记）
    let url = format!(
        "/api/git/status?cwd={}",
        url_encode(&repo.to_string_lossy())
    );
    let status = get(app(&repo, &repo), &url).await.json();
    assert_eq!(status["isGitRepository"], true, "{status}");
    let _: BTreeMap<String, Value> = BTreeMap::new();
}

fn history_fixture_git(sandbox: &Path, repo: &Path, args: &[&str]) -> String {
    history_fixture_git_at(sandbox, repo, args, None)
}

fn history_fixture_git_at(
    sandbox: &Path,
    repo: &Path,
    args: &[&str],
    date: Option<&str>,
) -> String {
    let result = std::process::Command::new("git")
        .current_dir(repo)
        .args(["-c", "commit.gpgSign=false", "-c", "tag.gpgSign=false"])
        .args(args)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", sandbox.join("gitconfig"))
        .env("GIT_AUTHOR_NAME", "测试作者")
        .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
        .env("GIT_COMMITTER_NAME", "测试作者")
        .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
        .envs(date.map(|date| ("GIT_COMMITTER_DATE", date)))
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "git {args:?}: {}",
        String::from_utf8_lossy(&result.stderr)
    );
    String::from_utf8(result.stdout)
        .unwrap()
        .trim_end()
        .to_string()
}

/// 拉取先尝试原生合并；只有 Git 拒绝覆盖本地改动时才搁置并重试。
#[tokio::test]
async fn git_pull_recovers_local_changes_without_dropping_backups() {
    for scenario in [
        "unrelated",
        "restored",
        "restore-conflict",
        "untracked-collision",
        "merge-conflict",
    ] {
        let sandbox = tempfile::tempdir().unwrap();
        let base = sandbox.path();
        let repo = base.join("repo");
        let remote = base.join("remote.git");
        let store = base.join("store");
        for path in [&repo, &remote, &store] {
            std::fs::create_dir(path).unwrap();
        }
        let git = |args: &[&str]| history_fixture_git(base, &repo, args);
        history_fixture_git(base, &remote, &["init", "--bare", "-qb", "main"]);
        git(&["init", "-qb", "main"]);
        git(&["config", "user.name", "测试作者"]);
        git(&["config", "user.email", "test@example.invalid"]);
        git(&["config", "commit.gpgSign", "false"]);
        git(&["config", "pull.ff", "true"]);
        let initial = (0..24).map(|i| format!("line {i}\n")).collect::<String>();
        let write = |path: &str, text: &str| std::fs::write(repo.join(path), text).unwrap();
        write("main.txt", &initial);
        write("staged.txt", "base\n");
        git(&["add", "."]);
        git(&["commit", "-qm", "base"]);
        git(&["remote", "add", "origin", remote.to_str().unwrap()]);
        git(&["push", "-qu", "origin", "main"]);
        let baseline = git(&["rev-parse", "HEAD"]);
        write("scratch.txt", "previous backup\n");
        git(&["stash", "push", "-u", "-m", "previous backup"]);
        let previous = git(&["rev-parse", "refs/stash"]);
        git(&["checkout", "-qb", "incoming"]);
        write("main.txt", &initial.replace("line 0\n", "remote\n"));
        if scenario == "untracked-collision" {
            write("scratch.txt", "remote file\n");
        }
        git(&["add", "."]);
        git(&["commit", "-qm", "remote update"]);
        let remote_tip = git(&["rev-parse", "HEAD"]);
        git(&["push", "-q", "origin", "incoming:main"]);
        git(&["checkout", "-q", "main"]);
        if scenario == "merge-conflict" {
            write(
                "main.txt",
                &initial.replace("line 0\n", "committed local edit\n"),
            );
            git(&["commit", "-qam", "local commit"]);
        }
        write("staged.txt", "staged\n");
        git(&["add", "staged.txt"]);
        write("staged.txt", "staged then edited\n");
        match scenario {
            "restored" => write("main.txt", &initial.replace("line 22", "local edit")),
            "restore-conflict" => write(
                "main.txt",
                &initial.replace("line 0\n", "uncommitted edit\n"),
            ),
            "merge-conflict" => write(
                "main.txt",
                &initial
                    .replace("line 0\n", "committed local edit\n")
                    .replace("line 22", "local edit"),
            ),
            _ => {}
        }
        write("scratch.txt", "untracked local file\n");
        let expected_local = std::fs::read_to_string(repo.join("main.txt")).unwrap();
        let mut payload = json!({"action":"pull", "cwd":repo});
        if scenario != "restore-conflict" {
            payload["remoteName"] = json!("origin");
        }
        let reply = call(
            app_with_agent_dir(&store, &repo, Some(&store)),
            "POST",
            "/api/git",
            Some(&payload.to_string()),
            &[],
        )
        .await;
        let value = reply.json();
        if scenario == "unrelated" {
            assert_eq!(reply.status, StatusCode::OK, "{value}");
            assert!(value["pullBackup"].is_null());
            assert_eq!(git(&["rev-parse", "refs/stash"]), previous);
        } else {
            let backup = if scenario == "restored" {
                assert_eq!(reply.status, StatusCode::OK, "{value}");
                &value["pullBackup"]
            } else {
                assert_eq!(reply.status, StatusCode::CONFLICT, "{scenario}: {value}");
                let recovery = &value["pullRecovery"];
                assert_eq!(
                    recovery["stage"],
                    if scenario == "merge-conflict" {
                        "pull"
                    } else {
                        "restore"
                    },
                    "{value}"
                );
                &recovery["backup"]
            };
            let backup = backup.as_str().unwrap();
            assert_eq!(git(&["rev-parse", "refs/stash"]), backup);
            assert_eq!(git(&["rev-parse", "stash@{1}"]), previous);
            assert_eq!(
                git(&["show", &format!("{backup}:main.txt")]),
                expected_local.trim_end()
            );
            assert_eq!(git(&["show", &format!("{backup}^2:staged.txt")]), "staged");
            assert_eq!(
                git(&["show", &format!("{backup}^3:scratch.txt")]),
                "untracked local file"
            );
        }
        if scenario == "merge-conflict" {
            assert_eq!(git(&["rev-parse", "MERGE_HEAD"]), remote_tip);
            assert_eq!(git(&["rev-parse", "HEAD^"]), baseline);
        } else {
            assert_eq!(git(&["rev-parse", "HEAD"]), remote_tip);
        }
        if matches!(scenario, "unrelated" | "restored") {
            assert_eq!(git(&["show", ":staged.txt"]), "staged");
            assert_eq!(
                std::fs::read_to_string(repo.join("staged.txt")).unwrap(),
                "staged then edited\n"
            );
            assert_eq!(
                std::fs::read_to_string(repo.join("scratch.txt")).unwrap(),
                "untracked local file\n"
            );
        }
        if scenario == "restored" {
            assert_eq!(
                std::fs::read_to_string(repo.join("main.txt")).unwrap(),
                initial
                    .replace("line 0\n", "remote\n")
                    .replace("line 22", "local edit")
            );
        }
        if scenario == "untracked-collision" {
            assert_eq!(
                std::fs::read_to_string(repo.join("scratch.txt")).unwrap(),
                "remote file\n"
            );
        }
    }
}

/// 操作区首屏直接显示当前改动；手动刷新才读取远程上的新提交。
#[tokio::test]
async fn git_panel_local_only_skips_fetch_without_changing_summary() {
    let sandbox = fixture_root("git-panel-local-only");
    let repo = sandbox.join("repo");
    let subdir = repo.join("src");
    let store = sandbox.join("store");
    let remote = sandbox.join("remote.git");
    std::fs::create_dir_all(&subdir).unwrap();
    std::fs::create_dir(&store).unwrap();
    let git = |args: &[&str]| history_fixture_git(&sandbox, &repo, args);
    git(&[
        "init",
        "--bare",
        "-q",
        "-b",
        "main",
        remote.to_str().unwrap(),
    ]);
    git(&["init", "-q", "-b", "main"]);
    std::fs::write(subdir.join("tracked.txt"), "旧行\n").unwrap();
    git(&["add", "src/tracked.txt"]);
    git(&["commit", "-qm", "base"]);
    git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    git(&["push", "-u", "origin", "main"]);
    git(&["branch", "side/nested"]);
    git(&["tag", "side/nested"]);
    git(&["checkout", "-qb", "remote-update"]);
    git(&["commit", "--allow-empty", "-qm", "remote update"]);
    git(&["push", remote.to_str().unwrap(), "HEAD:refs/heads/main"]);
    git(&["checkout", "-q", "main"]);
    git(&["branch", "-D", "remote-update"]);
    let base = git(&["rev-parse", "HEAD"]);
    std::fs::write(subdir.join("tracked.txt"), "新行\n").unwrap();
    std::fs::write(subdir.join("untracked.txt"), "一\n二\n").unwrap();
    std::fs::write(repo.join("outside.txt"), "不在 cwd 下\n").unwrap();

    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let cwd = url_encode(&subdir.to_string_lossy());
    let url = format!("/api/git?cwd={cwd}");
    let local_url = format!("{url}&localOnly=true");
    let response = get(router.clone(), &local_url).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    let local = response.json();
    assert_eq!(git(&["rev-parse", "refs/remotes/origin/main"]), base);
    assert_eq!(local["branch"], "main");
    assert_eq!(local["behind"], 0);
    assert_eq!(local["upstream"], "origin/main");
    assert_eq!(local["branches"], json!(["main", "side/nested"]));
    assert_eq!(local["tags"], json!(["side/nested"]));
    assert_eq!(local["changes"]["files"].as_array().unwrap().len(), 2);
    assert_eq!(local["changes"]["additions"], 3);
    assert_eq!(local["changes"]["deletions"], 1);

    // 首屏即使未传 localOnly 也只读本地引用，且先发清单、再发行数。
    let streamed = get(router.clone(), &format!("{url}&progressive=true")).await;
    assert_eq!(streamed.status, StatusCode::OK, "{}", streamed.text());
    let frames: Vec<serde_json::Value> = streamed
        .text()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    let mut partial = local.clone();
    partial["changes"]["additions"] = serde_json::Value::Null;
    partial["changes"]["deletions"] = serde_json::Value::Null;
    assert_eq!(
        frames,
        vec![
            json!({ "type": "summary", "data": partial }),
            json!({ "type": "lineStats", "data": { "additions": 3, "deletions": 1 } }),
        ]
    );
    assert_eq!(git(&["rev-parse", "refs/remotes/origin/main"]), base);

    let response = get(router.clone(), &url).await;
    assert_eq!(response.status, StatusCode::OK, "{}", response.text());
    let updated = response.json();
    let mut expected = local;
    expected["behind"] = json!(1);
    assert_eq!(updated, expected);
    assert_eq!(get(router, &local_url).await.json(), updated);
    std::fs::remove_dir_all(sandbox).unwrap();
}

/// Git 操作区的预览只读本地跟踪引用；确认只推所见提交，旧预览不能推新提交。
#[tokio::test]
async fn git_push_preview_pins_the_destination_and_commit() {
    let sandbox = fixture_root("git-push-preview");
    let repo = sandbox.join("repo");
    let store = sandbox.join("store");
    let remote = sandbox.join("remote.git");
    for path in [&repo, &store, &remote] {
        std::fs::create_dir(path).unwrap();
    }
    let git = |args: &[&str]| history_fixture_git(&sandbox, &repo, args);
    let remote_git = |args: &[&str]| history_fixture_git(&sandbox, &remote, args);
    remote_git(&["init", "--bare", "-q", "-b", "review"]);
    git(&["init", "-q", "-b", "main"]);
    git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    git(&["commit", "--allow-empty", "-qm", "base"]);
    git(&["push", "-u", "origin", "main:review"]);
    let base = git(&["rev-parse", "HEAD"]);
    std::fs::write(repo.join("review.txt"), "preview\n").unwrap();
    git(&["add", "review.txt"]);
    git(&["commit", "-qm", "review summary", "-m", "review body"]);
    let tip = git(&["rev-parse", "HEAD"]);
    git(&["tag", "-a", "local-only", "-m", "stay local"]);
    git(&["config", "push.followTags", "true"]);
    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let cwd = url_encode(&repo.to_string_lossy());
    let url = format!("/api/git/push-preview?cwd={cwd}");
    let first = get(router.clone(), &url).await;
    assert_eq!(first.status, StatusCode::OK, "{}", first.text());
    let preview = first.json();
    assert_eq!(preview["branch"], "main");
    assert_eq!(preview["remote"], "origin");
    assert_eq!(preview["targetBranch"], "review");
    assert_eq!(preview["hasTrackingRef"], true);
    assert_eq!(preview["usesPanelCredential"], true);
    assert_eq!(preview["commits"].as_array().unwrap().len(), 1);
    assert_eq!(preview["commits"][0]["hash"], tip);
    assert_eq!(preview["commits"][0]["subject"], "review summary");
    assert_eq!(remote_git(&["rev-parse", "refs/heads/review"]), base);
    let detail = get(
        router.clone(),
        &format!("/api/git/commit?cwd={cwd}&hash={tip}"),
    )
    .await
    .json();
    assert_eq!(detail["files"][0]["path"], "review.txt");
    assert!(detail["message"].as_str().unwrap().contains("review body"));
    let push = |preview: Value| {
        let body = json!({"cwd": repo, "action": "push", "previewToken": preview["token"]});
        let router = router.clone();
        async move { call(router, "POST", "/api/git", Some(&body.to_string()), &[]).await }
    };
    git(&["commit", "--allow-empty", "-qm", "new commit"]);
    let new_tip = git(&["rev-parse", "HEAD"]);
    let stale = push(preview).await;
    assert_eq!(stale.status, StatusCode::BAD_REQUEST, "{}", stale.text());
    assert_eq!(remote_git(&["rev-parse", "refs/heads/review"]), base);
    let current = get(router.clone(), &url).await.json();
    assert_eq!(current["commits"].as_array().unwrap().len(), 2);
    let pushed = push(current).await;
    assert_eq!(pushed.status, StatusCode::OK, "{}", pushed.text());
    assert_eq!(remote_git(&["rev-parse", "refs/heads/review"]), new_tip);
    assert_eq!(
        remote_git(&[
            "for-each-ref",
            "--format=%(refname)",
            "refs/heads",
            "refs/tags"
        ]),
        "refs/heads/review"
    );
    assert_eq!(get(router.clone(), &url).await.json()["commits"], json!([]));
    git(&["checkout", "-qb", "topic"]);
    let new_branch = get(router, &url).await.json();
    assert_eq!(new_branch["targetBranch"], "topic");
    assert_eq!(new_branch["hasTrackingRef"], false);
    assert_eq!(new_branch["commits"][0]["hash"], new_tip);
    std::fs::remove_dir_all(sandbox).unwrap();
}

/// 推送自动合并冲突时保留工作区；未检出的分支不能在当前工作树合并。
#[tokio::test]
async fn git_push_requires_merging_unseen_remote_commits_before_retrying() {
    let sandbox = tempfile::tempdir().unwrap();
    let base = sandbox.path();
    let repo = base.join("repo");
    let remote = base.join("remote.git");
    let store = base.join("store");
    for path in [&repo, &remote, &store] {
        std::fs::create_dir(path).unwrap();
    }
    let git = |args: &[&str]| history_fixture_git(base, &repo, args);
    let remote_git = |args: &[&str]| history_fixture_git(base, &remote, args);
    remote_git(&["init", "--bare", "-qb", "main"]);
    git(&["init", "-qb", "main"]);
    git(&["config", "user.name", "测试作者"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgSign", "false"]);
    git(&["config", "pull.ff", "true"]);
    git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    let file = repo.join("shared.txt");
    std::fs::write(&file, "base\n").unwrap();
    git(&["add", "shared.txt"]);
    git(&["commit", "-qm", "base"]);
    git(&["push", "-qu", "origin", "main"]);
    let initial = git(&["rev-parse", "HEAD"]);
    let writer = base.join("writer");
    history_fixture_git(
        base,
        base,
        &[
            "clone",
            "-q",
            remote.to_str().unwrap(),
            writer.to_str().unwrap(),
        ],
    );
    let write_git = |args: &[&str]| history_fixture_git(base, &writer, args);
    std::fs::write(writer.join("shared.txt"), "remote\n").unwrap();
    write_git(&["commit", "-qam", "remote edit"]);
    let remote_tip = write_git(&["rev-parse", "HEAD"]);
    std::fs::write(&file, "local\n").unwrap();
    git(&["commit", "-qam", "local edit"]);
    let local_tip = git(&["rev-parse", "HEAD"]);
    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let cwd = url_encode(&repo.to_string_lossy());
    let preview_url = format!("/api/git/push-preview?cwd={cwd}&remoteName=origin");
    let post = |action: &str, options: Value| {
        let mut payload = json!({"action": action, "cwd": repo, "remoteName": "origin"});
        payload
            .as_object_mut()
            .unwrap()
            .extend(options.as_object().unwrap().clone());
        let router = router.clone();
        async move { call(router, "POST", "/api/git", Some(&payload.to_string()), &[]).await }
    };
    let preview = get(router.clone(), &preview_url).await.json();
    let sidebar_preview = get(router.clone(), &format!("/api/git/push-preview?cwd={cwd}"))
        .await
        .json();
    git(&["branch", "--track", "topic", "origin/main"]);
    git(&["branch", "-f", "topic", &local_tip]);
    // 另一份克隆在预览后推送；本地尚未获取远程提交对象。
    write_git(&["push", "-q", "origin", "main"]);
    let unchecked = post("push_branch", json!({"branch": "topic"})).await;
    assert_eq!(
        unchecked.status,
        StatusCode::CONFLICT,
        "{}",
        unchecked.text()
    );
    assert_eq!(unchecked.json()["code"], "push_needs_pull");
    let conflict = post("push", json!({"previewToken": preview["token"]})).await;
    assert_eq!(conflict.status, StatusCode::CONFLICT, "{}", conflict.text());
    assert_eq!(conflict.json()["code"], "push_merge_conflict");
    assert_eq!(git(&["rev-parse", "MERGE_HEAD"]), remote_tip);
    assert_eq!(post("abort", json!({})).await.status, StatusCode::OK);
    let sidebar_body =
        json!({"action": "push", "cwd": repo, "previewToken": sidebar_preview["token"]});
    let sidebar = call(
        router.clone(),
        "POST",
        "/api/git",
        Some(&sidebar_body.to_string()),
        &[],
    )
    .await;
    assert_eq!(sidebar.status, StatusCode::CONFLICT, "{}", sidebar.text());
    assert_eq!(sidebar.json()["code"], "push_merge_conflict");
    assert_eq!(git(&["rev-parse", "origin/main"]), initial);
    assert_eq!(git(&["rev-parse", "HEAD"]), local_tip);
    assert_eq!(remote_git(&["rev-parse", "main"]), remote_tip);
    assert_eq!(git(&["rev-parse", "MERGE_HEAD"]), remote_tip);
    let merge_preview = get(router.clone(), &preview_url).await.json();
    let premature = post("push", json!({"previewToken": merge_preview["token"]})).await;
    assert_eq!(
        premature.status,
        StatusCode::BAD_REQUEST,
        "{}",
        premature.text()
    );
    assert_eq!(remote_git(&["rev-parse", "main"]), remote_tip);
    std::fs::write(&file, "resolved\n").unwrap();
    git(&["add", "shared.txt"]);
    let continued = post("continue", json!({})).await;
    assert_eq!(continued.status, StatusCode::OK, "{}", continued.text());
    assert_eq!(remote_git(&["rev-parse", "main"]), remote_tip);
    let refreshed = get(router.clone(), &preview_url).await.json();
    let pushed = post("push", json!({"previewToken": refreshed["token"]})).await;
    assert_eq!(pushed.status, StatusCode::OK, "{}", pushed.text());
    assert_eq!(
        remote_git(&["rev-parse", "main"]),
        git(&["rev-parse", "HEAD"])
    );
}

/// 自动同步读取实际推送地址；干净合并和仅快进都在同一次确认中完成。
#[tokio::test]
async fn git_push_merges_from_push_url_and_pushes_without_a_second_confirmation() {
    let sandbox = tempfile::tempdir().unwrap();
    let base = sandbox.path();
    let repo = base.join("repo");
    let source = base.join("fetch.git");
    let destination = base.join("publish.git");
    let store = base.join("store");
    for path in [&repo, &source, &destination, &store] {
        std::fs::create_dir(path).unwrap();
    }
    let git = |args: &[&str]| history_fixture_git(base, &repo, args);
    let publish_git = |args: &[&str]| history_fixture_git(base, &destination, args);
    for path in [&source, &destination] {
        history_fixture_git(base, path, &["init", "--bare", "-qb", "main"]);
    }
    git(&["init", "-qb", "main"]);
    git(&["config", "user.name", "测试作者"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgSign", "false"]);
    let file = repo.join("shared.txt");
    std::fs::write(&file, "base\n").unwrap();
    git(&["add", "shared.txt"]);
    git(&["commit", "-qm", "base"]);
    let initial = git(&["rev-parse", "HEAD"]);
    git(&["remote", "add", "origin", source.to_str().unwrap()]);
    git(&["push", "-qu", "origin", "main"]);
    git(&["push", "-q", destination.to_str().unwrap(), "main"]);
    git(&[
        "remote",
        "set-url",
        "--push",
        "origin",
        destination.to_str().unwrap(),
    ]);
    let writer = base.join("writer");
    git(&[
        "clone",
        "-q",
        destination.to_str().unwrap(),
        writer.to_str().unwrap(),
    ]);
    let write_git = |args: &[&str]| history_fixture_git(base, &writer, args);
    std::fs::write(writer.join("shared.txt"), "published\n").unwrap();
    write_git(&["commit", "-qam", "published update"]);
    write_git(&["push", "-q", "origin", "main"]);
    let remote_tip = write_git(&["rev-parse", "HEAD"]);
    std::fs::write(repo.join("local.txt"), "local\n").unwrap();
    git(&["add", "local.txt"]);
    git(&["commit", "-qm", "local edit"]);
    let local_tip = git(&["rev-parse", "HEAD"]);
    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let cwd = url_encode(&repo.to_string_lossy());
    let url = format!("/api/git/push-preview?cwd={cwd}&remoteName=origin");
    let push = |preview: Value| {
        let payload = json!({"action": "push", "cwd": repo, "remoteName": "origin", "previewToken": preview["token"]});
        let router = router.clone();
        async move { call(router, "POST", "/api/git", Some(&payload.to_string()), &[]).await }
    };
    let preview = get(router.clone(), &url).await.json();
    assert_eq!(preview["usesPanelCredential"], false);
    std::fs::write(&file, "uncommitted\n").unwrap();
    let blocked = push(preview.clone()).await;
    assert_eq!(blocked.status, StatusCode::CONFLICT, "{}", blocked.text());
    assert_eq!(blocked.json()["code"], "push_merge_blocked");
    assert_eq!(git(&["rev-parse", "HEAD"]), local_tip);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "uncommitted\n");
    assert_eq!(publish_git(&["rev-parse", "main"]), remote_tip);
    std::fs::write(&file, "base\n").unwrap();
    let pushed = push(preview).await;
    assert_eq!(pushed.status, StatusCode::OK, "{}", pushed.text());
    let merged = git(&["rev-parse", "HEAD"]);
    assert_eq!(
        git(&["rev-list", "--parents", "-1", "HEAD"]),
        format!("{merged} {local_tip} {remote_tip}")
    );
    assert_eq!(publish_git(&["rev-parse", "main"]), merged);
    assert_eq!(
        history_fixture_git(base, &source, &["rev-parse", "main"]),
        initial
    );
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "published\n");
    write_git(&["pull", "-q", "--ff-only"]);
    write_git(&["commit", "--allow-empty", "-qm", "one more remote commit"]);
    write_git(&["push", "-q", "origin", "main"]);
    let tip = write_git(&["rev-parse", "HEAD"]);
    let fast_forward = push(get(router.clone(), &url).await.json()).await;
    assert_eq!(
        fast_forward.status,
        StatusCode::OK,
        "{}",
        fast_forward.text()
    );
    assert_eq!(git(&["rev-parse", "HEAD"]), tip);
    assert_eq!(git(&["rev-parse", "HEAD^"],), merged);
    assert_eq!(publish_git(&["rev-parse", "main"]), tip);
}

/// 「远程」选择器维护本地配置，并将获取、拉取、推送和标签操作指向选中的地址。
#[tokio::test]
async fn git_panel_manages_and_uses_selected_remote() {
    let sandbox = tempfile::tempdir().unwrap();
    let base = sandbox.path();
    let repo = base.join("repo");
    let store = base.join("store");
    let origin = base.join("origin.git");
    let mirror = base.join("mirror.git");
    for path in [&repo, &store, &origin, &mirror] {
        std::fs::create_dir(path).unwrap();
    }
    let git = |args: &[&str]| history_fixture_git(base, &repo, args);
    let origin_git = |args: &[&str]| history_fixture_git(base, &origin, args);
    let mirror_git = |args: &[&str]| history_fixture_git(base, &mirror, args);
    for bare in [&origin, &mirror] {
        history_fixture_git(base, bare, &["init", "--bare", "-qb", "main"]);
    }
    git(&["init", "-qb", "main"]);
    git(&["commit", "--allow-empty", "-qm", "base"]);
    let initial = git(&["rev-parse", "HEAD"]);
    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let cwd = url_encode(&repo.to_string_lossy());
    let status = format!("/api/git?cwd={cwd}&localOnly=true");
    let preview_url = format!("/api/git/push-preview?cwd={cwd}&remoteName=mirror");
    let post = |action: &str, name: &str, extra: Value| {
        let mut body = json!({"cwd": repo, "action": action, "remoteName": name});
        body.as_object_mut()
            .unwrap()
            .extend(extra.as_object().unwrap().clone());
        let router = router.clone();
        async move { call(router, "POST", "/api/git", Some(&body.to_string()), &[]).await }
    };
    assert_eq!(
        get(router.clone(), &format!("{status}&remoteName="))
            .await
            .json()["remotes"],
        json!([])
    );
    let added = post("add_remote", "origin", json!({"remoteUrl": origin})).await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.text());
    git(&["push", "-u", "origin", "main"]);
    let added = post("add_remote", "mirror", json!({"remoteUrl": origin})).await;
    assert_eq!(added.status, StatusCode::OK, "{}", added.text());
    let edited = post("set_remote_url", "mirror", json!({"remoteUrl": mirror})).await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.text());
    let selected = get(router.clone(), &format!("{status}&remoteName=mirror"))
        .await
        .json();
    assert_eq!(selected["remotes"], json!(["mirror", "origin"]));
    assert_eq!(selected["remoteName"], "mirror");
    assert_eq!(selected["remoteConfigUrl"], json!(mirror));
    assert_eq!(selected["upstreamRemote"], "origin");
    assert_eq!(
        get(router.clone(), &status).await.json()["remote"],
        json!(origin)
    );
    assert_eq!(
        post("add_remote", "-x", json!({"remoteUrl": mirror}))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        post("add_remote", "bad", json!({"remoteUrl": "ext::disabled"}))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    let mismatched = post(
        "fetch",
        "mirror",
        json!({"credentialRemote": origin, "credential": {"kind": "ssh", "secret": "fixture"}}),
    )
    .await;
    assert_eq!(mismatched.status, StatusCode::BAD_REQUEST);
    assert!(mismatched.text().contains("not for this destination"));

    // 旧预览不能用来推送到另一个名字或修改后的地址。
    let before = get(router.clone(), &preview_url).await.json();
    assert_eq!(before["targetBranch"], "main");
    assert_eq!(before["usesPanelCredential"], true);
    assert_eq!(
        post("push", "origin", json!({"previewToken": before["token"]}))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    git(&[
        "remote",
        "set-url",
        "--push",
        "mirror",
        origin.to_str().unwrap(),
    ]);
    assert_eq!(
        post("push", "mirror", json!({"previewToken": before["token"]}))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        get(router.clone(), &preview_url).await.json()["usesPanelCredential"],
        false
    );
    git(&["config", "--unset", "remote.mirror.pushurl"]);
    git(&["commit", "--allow-empty", "-qm", "mirror tip"]);
    let tip = git(&["rev-parse", "HEAD"]);
    let current = get(router.clone(), &preview_url).await.json();
    let pushed = post("push", "mirror", json!({"previewToken": current["token"]})).await;
    assert_eq!(pushed.status, StatusCode::OK, "{}", pushed.text());
    assert_eq!(mirror_git(&["rev-parse", "refs/heads/main"]), tip);
    assert_eq!(origin_git(&["rev-parse", "refs/heads/main"]), initial);
    git(&["tag", "v1"]);
    let tagged = post("push_tag", "mirror", json!({"tag": "v1"})).await;
    assert_eq!(tagged.status, StatusCode::OK, "{}", tagged.text());
    assert_eq!(mirror_git(&["tag", "--list"]), "v1");
    assert_eq!(origin_git(&["tag", "--list"]), "");
    git(&["reset", "--hard", &initial]);
    git(&["update-ref", "-d", "refs/remotes/mirror/main"]);
    let fetched = post("fetch", "mirror", json!({})).await;
    assert_eq!(fetched.status, StatusCode::OK, "{}", fetched.text());
    assert_eq!(git(&["rev-parse", "refs/remotes/mirror/main"]), tip);
    assert_eq!(git(&["rev-parse", "HEAD"]), initial);
    let pulled = post("pull", "mirror", json!({})).await;
    assert_eq!(pulled.status, StatusCode::OK, "{}", pulled.text());
    assert_eq!(git(&["rev-parse", "HEAD"]), tip);
    assert_eq!(git(&["config", "branch.main.remote"]), "origin");
    let removed = post("remove_remote", "mirror", json!({})).await;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.text());
    assert_eq!(removed.json()["remotes"], json!(["origin"]));
    assert_eq!(removed.json()["remoteName"], "origin");
    assert_eq!(mirror_git(&["rev-parse", "refs/heads/main"]), tip);
    assert_eq!(
        post("fetch", "mirror", json!({})).await.status,
        StatusCode::BAD_REQUEST
    );
}

/// 「最近提交」按分支引用更新顺序去重，只使用本地分支且最多展示五条。
#[tokio::test]
async fn git_recent_branches_follow_local_reflog_activity() {
    let fixture = tempfile::tempdir().unwrap();
    let repo = fixture.path().join("repo");
    let store = fixture.path().join("store");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir(&store).unwrap();
    let git = |time, args: &[&str]| {
        history_fixture_git_at(fixture.path(), &repo, args, Some(&format!("{time} +0000")))
    };
    git(1700000000, &["init", "-qb", "main"]);
    git(1700000000, &["config", "core.logAllRefUpdates", "true"]);
    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let uri = format!("/api/git/refs?cwd={}", url_encode(&repo.to_string_lossy()));
    assert_eq!(
        get(router.clone(), &uri).await.json()["recentBranches"],
        json!([])
    );

    git(1700000001, &["commit", "--allow-empty", "-qm", "initial"]);
    let initial = git(1700000001, &["rev-parse", "HEAD"]);
    for (index, name) in ["a", "b", "c", "feature/d", "e", "f"]
        .into_iter()
        .enumerate()
    {
        git(1700000002 + index, &["branch", name]);
    }
    git(1700000020, &["commit", "--allow-empty", "-qm", "new"]);
    git(1700000021, &["reset", "--hard", &initial]);
    git(1700000022, &["branch", "-D", "e"]);
    git(
        1700000023,
        &["update-ref", "refs/remotes/origin/test", "HEAD"],
    );
    git(1700000024, &["checkout", "-q", "a"]);
    let reply = get(router, &uri).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    assert_eq!(
        reply.json()["recentBranches"],
        json!([
            "refs/heads/main",
            "refs/heads/f",
            "refs/heads/feature/d",
            "refs/heads/c",
            "refs/heads/b"
        ])
    );
}

/// 三栏历史面板依赖全名引用、第一父提交文件列表和完整的分支归属。
#[tokio::test]
async fn git_history_lists_refs_and_reads_root_rename_and_merge_details() {
    let sandbox = fixture_root("git-history");
    let repo = sandbox.join("repo");
    let store = sandbox.join("store");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir(&store).unwrap();
    let git = |args: &[&str]| history_fixture_git(&sandbox, &repo, args);
    git(&["init", "-q", "-b", "main"]);
    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let cwd = url_encode(&repo.to_string_lossy());
    assert_eq!(
        get(router.clone(), &format!("/api/git/history?cwd={cwd}"))
            .await
            .json(),
        json!({"start":null,"commits":[],"nextOffset":null})
    );

    std::fs::write(repo.join("原 文件.txt"), "内容\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "根提交"]);
    let root = git(&["rev-parse", "HEAD"]);
    git(&["tag", "-am", "发布标签", "v1"]);
    git(&["checkout", "-qb", "feature/example"]);
    std::fs::write(repo.join("feature.txt"), "新功能\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "功能分支"]);
    let side = git(&["rev-parse", "HEAD"]);
    git(&["update-ref", "refs/remotes/origin/example", &side]);
    git(&[
        "symbolic-ref",
        "refs/remotes/origin/HEAD",
        "refs/remotes/origin/example",
    ]);
    git(&["checkout", "-q", "main"]);
    git(&["mv", "原 文件.txt", "新 文件.txt"]);
    git(&["commit", "-qm", "重命名"]);
    let renamed = git(&["rev-parse", "HEAD"]);
    git(&[
        "merge",
        "--no-ff",
        "-qm",
        "合并功能\n\n提交正文",
        "feature/example",
    ]);
    let merge = git(&["rev-parse", "HEAD"]);

    let refs = get(router.clone(), &format!("/api/git/refs?cwd={cwd}"))
        .await
        .json();
    assert_eq!(refs["headBranch"], "refs/heads/main");
    assert_eq!(
        refs["refs"],
        json!([
            {"name":"refs/heads/feature/example","commit":side},
            {"name":"refs/heads/main","commit":merge},
            {"name":"refs/remotes/origin/example","commit":side},
            {"name":"refs/tags/v1","commit":root}
        ])
    );
    for (reference, expected) in [
        ("HEAD", &merge),
        ("refs/remotes/origin/example", &side),
        ("refs/tags/v1", &root),
    ] {
        let uri = format!("/api/git/history?cwd={cwd}&ref={}", url_encode(reference));
        let history = get(router.clone(), &uri).await.json();
        assert_eq!(
            history["commits"][0]["hash"],
            expected.as_str(),
            "{history}"
        );
        assert_eq!(history["commits"][0]["author"], "测试作者");
        assert!(history["commits"][0]["authoredAt"]
            .as_str()
            .unwrap()
            .contains('T'));
        assert_eq!(
            history["commits"].as_array().unwrap().last().unwrap()["hash"],
            root
        );
    }
    for (hash, files, containing_branches) in [
        (
            &root,
            json!([{"status":"A","path":"原 文件.txt","oldPath":null}]),
            json!([
                {"name":"refs/heads/feature/example","isTip":false},
                {"name":"refs/heads/main","isTip":false},
                {"name":"refs/remotes/origin/example","isTip":false}
            ]),
        ),
        (
            &renamed,
            json!([{"status":"R100","path":"新 文件.txt","oldPath":"原 文件.txt"}]),
            json!([{"name":"refs/heads/main","isTip":false}]),
        ),
        (
            &side,
            json!([{"status":"A","path":"feature.txt","oldPath":null}]),
            json!([
                {"name":"refs/heads/feature/example","isTip":true},
                {"name":"refs/heads/main","isTip":false},
                {"name":"refs/remotes/origin/example","isTip":true}
            ]),
        ),
        (
            &merge,
            json!([{"status":"A","path":"feature.txt","oldPath":null}]),
            json!([{"name":"refs/heads/main","isTip":true}]),
        ),
    ] {
        let detail = get(
            router.clone(),
            &format!("/api/git/commit?cwd={cwd}&hash={hash}"),
        )
        .await
        .json();
        assert_eq!(detail["hash"], hash.as_str());
        assert_eq!(detail["files"], files, "{detail}");
        assert_eq!(
            detail["containingBranches"], containing_branches,
            "{detail}"
        );
        assert_eq!(detail["authorEmail"], "test@example.invalid");
        if hash == &merge {
            assert_eq!(detail["parents"], json!([renamed, side]));
            assert_eq!(detail["message"], "合并功能\n\n提交正文");
        }
    }
    let merge_file = get(
        router.clone(),
        &format!("/api/git/workspace-diff?cwd={cwd}&scope=commit&path=feature.txt&hash={merge}"),
    )
    .await
    .json();
    // feature.txt 在第二父提交已存在；只有与第一父提交比较才会显示新增。
    assert!(
        merge_file["patch"]
            .as_str()
            .is_some_and(|patch| patch.contains("+新功能")),
        "{merge_file}"
    );
    let rename = get(
        router.clone(),
        &format!(
            "/api/git/workspace-diff?cwd={cwd}&scope=commit&path={}&hash={renamed}&oldPath={}",
            url_encode("新 文件.txt"),
            url_encode("原 文件.txt")
        ),
    )
    .await
    .json();
    assert!(
        rename["patch"]
            .as_str()
            .is_some_and(|patch| patch.contains("similarity index 100%")),
        "{rename}"
    );

    let tree = git(&["rev-parse", "HEAD^{tree}"]);
    let tagged_only = git(&["commit-tree", &tree, "-m", "仅有标签"]);
    git(&["tag", "tagged-only", &tagged_only]);
    let tagged_detail = get(
        router.clone(),
        &format!("/api/git/commit?cwd={cwd}&hash={tagged_only}"),
    )
    .await
    .json();
    assert_eq!(tagged_detail["containingBranches"], json!([]));

    assert_eq!(
        get(
            router.clone(),
            &format!("/api/git/history?cwd={cwd}&ref=refs%2Fheads%2Fmain%5E")
        )
        .await
        .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        get(router, &format!("/api/git/commit?cwd={cwd}&hash=HEAD"))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(git(&["status", "--porcelain"]), "");
    assert_eq!(git(&["symbolic-ref", "HEAD"]), "refs/heads/main");

    let sub = repo.join("sub");
    std::fs::create_dir(&sub).unwrap();
    let restricted = app_with_agent_dir(&store, &sub, Some(&store));
    let uri = format!("/api/git/refs?cwd={}", url_encode(&sub.to_string_lossy()));
    assert_eq!(get(restricted, &uri).await.status, StatusCode::FORBIDDEN);
    std::fs::remove_dir_all(sandbox).unwrap();
}

/// Git 工作区分支栏从 refs 读取收藏，按仓库隔离并以完整引用名区分本地和远程分支。
#[tokio::test]
async fn git_branch_favorites_persist_per_repository() {
    let sandbox = fixture_root("branch-favorites");
    let repo = sandbox.join("repo");
    let other = sandbox.join("other");
    let sub = repo.join("sub");
    let store = sandbox.join("store");
    std::fs::create_dir_all(&sub).unwrap();
    std::fs::create_dir(&other).unwrap();
    std::fs::create_dir(&store).unwrap();
    for root in [&repo, &other] {
        let git = |args: &[&str]| history_fixture_git(&sandbox, root, args);
        git(&["init", "-q", "-b", "main"]);
        git(&["commit", "--allow-empty", "-qm", "init"]);
        git(&["branch", "topic"]);
        git(&["update-ref", "refs/remotes/origin/topic", "HEAD"]);
        git(&[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/topic",
        ]);
        git(&["tag", "topic"]);
    }
    let app = || app_with_agent_dir(&store, &sandbox, Some(&store));
    let refs_uri =
        |root: &Path| format!("/api/git/refs?cwd={}", url_encode(&root.to_string_lossy()));
    let change = |router, name: &str, favorite| {
        let body = json!({ "cwd": sub, "ref": name, "favorite": favorite }).to_string();
        async move { call(router, "PUT", "/api/git/branch-favorite", Some(&body), &[]).await }
    };
    let local = "refs/heads/topic";
    let remote = "refs/remotes/origin/topic";
    assert_eq!(
        get(app(), &refs_uri(&repo)).await.json()["favoriteBranches"],
        json!([])
    );
    for name in [local, remote, local] {
        let reply = change(app(), name, true).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    }
    for name in [
        "refs/tags/topic",
        "refs/remotes/origin/HEAD",
        "refs/heads/missing",
    ] {
        assert_eq!(
            change(app(), name, true).await.status,
            StatusCode::BAD_REQUEST
        );
    }
    let restricted = app_with_agent_dir(&store, &sub, Some(&store));
    assert_eq!(
        change(restricted, local, false).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        get(app(), &refs_uri(&repo)).await.json()["favoriteBranches"],
        json!([local, remote])
    );
    assert_eq!(
        get(app(), &refs_uri(&other)).await.json()["favoriteBranches"],
        json!([])
    );
    assert_eq!(change(app(), local, false).await.status, StatusCode::OK);
    assert_eq!(
        get(app(), &refs_uri(&sub)).await.json()["favoriteBranches"],
        json!([remote])
    );
    assert_eq!(
        history_fixture_git(&sandbox, &repo, &["symbolic-ref", "HEAD"]),
        "refs/heads/main"
    );
    std::fs::remove_dir_all(sandbox).unwrap();
}

async fn history_action_request(router: axum::Router, body: Value) -> Reply {
    call(
        router,
        "POST",
        "/api/git/history-action",
        Some(&body.to_string()),
        &[],
    )
    .await
}

/// 右键重置的四种模式必须分别处理 HEAD、暂存区和工作树，且拒绝过期的确认框。
#[tokio::test]
async fn git_history_reset_modes_and_stale_head() {
    let sandbox = fixture_root("history-reset");
    let repo = sandbox.join("repo");
    let store = sandbox.join("store");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir(&store).unwrap();
    let git = |args: &[&str]| history_fixture_git(&sandbox, &repo, args);
    git(&["init", "-q", "-b", "main"]);
    let tracked = repo.join("tracked.txt");
    let local = repo.join("local.txt");
    std::fs::write(&tracked, "old\n").unwrap();
    std::fs::write(&local, "original\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "old"]);
    let target = git(&["rev-parse", "HEAD"]);
    std::fs::write(&tracked, "new\n").unwrap();
    git(&["commit", "-qam", "new"]);
    let tip = git(&["rev-parse", "HEAD"]);
    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let payload = |mode: &str, branch: &str, head: &str| json!({ "cwd": repo, "hash": target, "expectedBranch": branch, "expectedHead": head, "action": "reset", "mode": mode });
    for (branch, head) in [
        ("refs/heads/other", tip.as_str()),
        ("refs/heads/main", target.as_str()),
    ] {
        let denied = history_action_request(router.clone(), payload("hard", branch, head)).await;
        assert_eq!(denied.status, StatusCode::BAD_REQUEST, "{}", denied.text());
        assert_eq!(git(&["rev-parse", "HEAD"]), tip);
    }
    for (mode, index, worktree, local_text) in [
        ("soft", "new", "new\n", "local\n"),
        ("mixed", "old", "new\n", "local\n"),
        ("keep", "old", "old\n", "local\n"),
        ("hard", "old", "old\n", "original\n"),
    ] {
        git(&["reset", "--hard", &tip]);
        std::fs::write(&local, "local\n").unwrap();
        let reply =
            history_action_request(router.clone(), payload(mode, "refs/heads/main", &tip)).await;
        assert_eq!(reply.status, StatusCode::OK, "{mode}: {}", reply.text());
        assert_eq!(git(&["rev-parse", "HEAD"]), target);
        assert_eq!(git(&["symbolic-ref", "HEAD"]), "refs/heads/main");
        assert_eq!(git(&["show", ":tracked.txt"]), index);
        assert_eq!(std::fs::read_to_string(&tracked).unwrap(), worktree);
        assert_eq!(std::fs::read_to_string(&local).unwrap(), local_text);
    }
    std::fs::remove_dir_all(sandbox).unwrap();
}

/// 右键优选将历史提交应用到当前分支，冲突不会被吞掉或自动中止。
#[tokio::test]
async fn git_history_cherry_pick_keeps_conflicts_for_resolution() {
    let sandbox = fixture_root("history-pick");
    let repo = sandbox.join("repo");
    let store = sandbox.join("store");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir(&store).unwrap();
    let git = |args: &[&str]| history_fixture_git(&sandbox, &repo, args);
    git(&["init", "-q", "-b", "main"]);
    let file = repo.join("tracked.txt");
    std::fs::write(&file, "base\n").unwrap();
    git(&["add", "."]);
    git(&["commit", "-qm", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    git(&["checkout", "-qb", "feature"]);
    std::fs::write(&file, "picked\n").unwrap();
    git(&["commit", "-qam", "feature"]);
    let target = git(&["rev-parse", "HEAD"]);
    git(&["checkout", "-q", "main"]);
    git(&["commit", "--allow-empty", "-qm", "main"]);
    let head = git(&["rev-parse", "HEAD"]);
    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let body = |hash: &str, head: &str| json!({ "cwd": repo, "hash": hash, "expectedBranch": "refs/heads/main", "expectedHead": head, "action": "cherry_pick" });
    let rejected = history_action_request(router.clone(), body(&target[..8], &head)).await;
    assert_eq!(rejected.status, StatusCode::BAD_REQUEST);
    let picked = history_action_request(router.clone(), body(&target, &head)).await;
    assert_eq!(picked.status, StatusCode::OK, "{}", picked.text());
    assert_eq!(git(&["rev-parse", "HEAD^"]), head);
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "picked\n");
    git(&["reset", "--hard", &base]);
    std::fs::write(&file, "main conflict\n").unwrap();
    git(&["commit", "-qam", "conflict"]);
    let conflict_head = git(&["rev-parse", "HEAD"]);
    let conflict = history_action_request(router.clone(), body(&target, &conflict_head)).await;
    assert_eq!(conflict.status, StatusCode::BAD_REQUEST);
    assert_eq!(git(&["rev-parse", "CHERRY_PICK_HEAD"]), target);
    assert_eq!(git(&["rev-parse", "HEAD"]), conflict_head);
    let reset = history_action_request(router, json!({ "cwd": repo, "hash": base, "expectedBranch": "refs/heads/main", "expectedHead": conflict_head, "action": "reset", "mode": "hard" })).await;
    assert_eq!(reset.status, StatusCode::BAD_REQUEST);
    assert_eq!(git(&["rev-parse", "CHERRY_PICK_HEAD"]), target);
    std::fs::remove_dir_all(sandbox).unwrap();
}

/// 三栏弹窗逐个提交合并结果，状态区只移除已确认的文件。
#[tokio::test]
async fn git_workspace_resolves_one_conflict_at_a_time() {
    let sandbox = fixture_root("git-merge-conflicts");
    let repo = sandbox.join("repo");
    let store = sandbox.join("store");
    for path in [&repo, &store] {
        std::fs::create_dir(path).unwrap();
    }
    let git = |args: &[&str]| history_fixture_git(&sandbox, &repo, args);
    let files = ["a 文本.txt", "b.txt"];
    let write_both = |text| {
        for file in files {
            std::fs::write(repo.join(file), text).unwrap();
        }
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.name", "测试用户"]);
    git(&["config", "user.email", "test@example.invalid"]);
    git(&["config", "commit.gpgSign", "false"]);
    write_both("base\n");
    git(&["add", "."]);
    git(&["commit", "-qm", "base"]);
    git(&["checkout", "-qb", "incoming"]);
    write_both("remote\n");
    git(&["commit", "-qam", "incoming"]);
    git(&["checkout", "-q", "main"]);
    write_both("local\n");
    git(&["commit", "-qam", "main"]);
    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let cwd = url_encode(&repo.to_string_lossy());
    let status_url = format!("/api/git?cwd={cwd}");
    let conflict_url =
        |path: &str| format!("/api/git/conflict?cwd={cwd}&path={}", url_encode(path));
    let started = call(
        router.clone(),
        "POST",
        "/api/git",
        Some(&json!({"cwd":repo,"action":"merge","branch":"incoming"}).to_string()),
        &[],
    )
    .await;
    assert_eq!(started.status, StatusCode::BAD_REQUEST);
    assert_eq!(
        get(router.clone(), &status_url).await.json()["mergeConflicts"],
        json!(files)
    );
    let invalid = get(router.clone(), &conflict_url("../gitconfig")).await;
    assert_eq!(invalid.status, StatusCode::BAD_REQUEST);
    for (index, path) in files.iter().enumerate() {
        let response = get(router.clone(), &conflict_url(path)).await;
        assert_eq!(response.status, StatusCode::OK, "{}", response.text());
        let conflict = response.json();
        assert_eq!(conflict["local"], "local\n");
        assert_eq!(conflict["incoming"], "remote\n");
        assert!(conflict["result"].as_str().unwrap().contains("<<<<<<<"));
        let resolved = call(router.clone(), "POST", "/api/git/conflict", Some(&json!({"cwd":repo,"path":path,"token":conflict["token"],"resolution":{"kind":"text","content":"local and remote\n"}}).to_string()), &[]).await;
        assert_eq!(resolved.status, StatusCode::OK, "{}", resolved.text());
        assert_eq!(
            resolved.json()["mergeConflicts"],
            json!(&files[index + 1..])
        );
        assert_eq!(resolved.json()["operation"], "merge");
    }
    let continued = call(
        router,
        "POST",
        "/api/git",
        Some(&json!({"cwd":repo,"action":"continue"}).to_string()),
        &[],
    )
    .await;
    assert_eq!(continued.status, StatusCode::OK, "{}", continued.text());
    assert!(continued.json()["operation"].is_null());
    assert_eq!(
        git(&["rev-list", "--parents", "-1", "HEAD"])
            .split_whitespace()
            .count(),
        3
    );
    assert!(git(&["status", "--porcelain"]).is_empty());
    std::fs::remove_dir_all(sandbox).unwrap();
}

/// 分支与标签菜单使用全名引用，对临时远端执行实际推送、更新和删除。
#[tokio::test]
async fn git_history_ref_menu_uses_the_selected_ref_and_checked_out_target() {
    let sandbox = fixture_root("history-refs-actions");
    let repo = sandbox.join("repo");
    let store = sandbox.join("store");
    let remote = sandbox.join("remote.git");
    for path in [&repo, &store, &remote] {
        std::fs::create_dir(path).unwrap();
    }
    let git = |args: &[&str]| history_fixture_git(&sandbox, &repo, args);
    let remote_git = |args: &[&str]| history_fixture_git(&sandbox, &remote, args);
    remote_git(&["init", "--bare", "-q", "-b", "main"]);
    git(&["init", "-q", "-b", "main"]);
    git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    git(&["commit", "--allow-empty", "-qm", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    git(&["push", "-u", "origin", "main"]);
    git(&["tag", "feature"]);
    git(&["checkout", "-qb", "feature"]);
    git(&["commit", "--allow-empty", "-qm", "feature change"]);
    let tip = git(&["rev-parse", "HEAD"]);
    git(&["checkout", "-q", "main"]);
    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let call_ref = |reference: &str, mut payload: Value| {
        payload["cwd"] = json!(repo);
        payload["ref"] = json!(reference);
        let router = router.clone();
        async move {
            call(
                router,
                "POST",
                "/api/git/ref-action",
                Some(&payload.to_string()),
                &[],
            )
            .await
        }
    };
    let run = |reference: &str, payload: Value| {
        let reply = call_ref(reference, payload);
        async move {
            let reply = reply.await;
            assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
        }
    };
    run(
        "refs/heads/feature",
        json!({"action":"push","remote":"origin","targetBranch":"review"}),
    )
    .await;
    assert_eq!(remote_git(&["rev-parse", "refs/heads/review"]), tip);
    let refs = get(
        router.clone(),
        &format!("/api/git/refs?cwd={}", url_encode(&repo.to_string_lossy())),
    )
    .await
    .json();
    assert_eq!(
        refs["upstreams"]["refs/heads/feature"],
        json!({"remote":"origin","branch":"review"})
    );
    run("refs/remotes/origin/review", json!({"action":"checkout"})).await;
    assert_eq!(git(&["symbolic-ref", "HEAD"]), "refs/heads/review");
    run(
        "refs/remotes/origin/review",
        json!({"action":"create_branch","newBranch":"trial"}),
    )
    .await;
    assert_eq!(git(&["rev-parse", "refs/heads/trial"]), tip);
    run(
        "refs/heads/trial",
        json!({"action":"rename","newBranch":"renamed"}),
    )
    .await;
    assert_eq!(git(&["symbolic-ref", "HEAD"]), "refs/heads/renamed");
    run("refs/heads/main", json!({"action":"checkout"})).await;
    let refused = call_ref(
        "refs/remotes/origin/review",
        json!({"action":"merge","expectedBranch":"refs/heads/feature"}),
    )
    .await;
    assert_eq!(refused.status, StatusCode::BAD_REQUEST);
    assert_eq!(git(&["rev-parse", "HEAD"]), base);
    run(
        "refs/remotes/origin/review",
        json!({"action":"merge","expectedBranch":"refs/heads/main"}),
    )
    .await;
    assert_eq!(git(&["rev-parse", "HEAD"]), tip);
    git(&["commit", "--allow-empty", "-qm", "new remote tip"]);
    let advanced = git(&["rev-parse", "HEAD"]);
    git(&["push", "origin", "main:review"]);
    run("refs/heads/feature", json!({"action":"update"})).await;
    assert_eq!(git(&["rev-parse", "refs/heads/feature"]), advanced);
    assert_eq!(git(&["symbolic-ref", "HEAD"]), "refs/heads/main");
    let missing = call_ref("refs/heads/local-copy", json!({"action":"delete"})).await;
    assert_eq!(missing.status, StatusCode::BAD_REQUEST);
    run("refs/tags/feature", json!({"action":"checkout"})).await;
    assert_eq!(git(&["rev-parse", "HEAD"]), base);
    run("refs/tags/feature", json!({"action":"push_tag"})).await;
    run("refs/tags/feature", json!({"action":"delete"})).await;
    assert_eq!(remote_git(&["rev-parse", "refs/tags/feature"]), base);
    run("refs/heads/main", json!({"action":"checkout"})).await;
    run("refs/heads/renamed", json!({"action":"delete"})).await;
    run("refs/remotes/origin/review", json!({"action":"delete"})).await;
    assert_eq!(
        remote_git(&["for-each-ref", "--format=%(refname)", "refs/heads"]),
        "refs/heads/main"
    );
    std::fs::remove_dir_all(sandbox).unwrap();
}

/// 侧栏和历史的删除菜单按列表区分同名引用，只有本地分支可明确跳过合并检查。
#[tokio::test]
async fn git_ref_delete_keeps_same_named_branches_and_linked_worktrees_separate() {
    let sandbox = fixture_root("git-delete-ref-scope");
    let repo = sandbox.join("repo");
    let store = sandbox.join("store");
    let remote = sandbox.join("remote.git");
    let linked = sandbox.join("linked");
    for path in [&repo, &store, &remote] {
        std::fs::create_dir(path).unwrap();
    }
    let git = |args: &[&str]| history_fixture_git(&sandbox, &repo, args);
    let remote_git = |args: &[&str]| history_fixture_git(&sandbox, &remote, args);
    remote_git(&["init", "--bare", "-q", "-b", "main"]);
    git(&["init", "-q", "-b", "main"]);
    git(&["remote", "add", "origin", remote.to_str().unwrap()]);
    git(&["commit", "--allow-empty", "-qm", "base"]);
    let base = git(&["rev-parse", "HEAD"]);
    git(&[
        "push",
        "origin",
        "HEAD:refs/heads/main",
        "HEAD:refs/heads/topic/feature",
    ]);
    git(&[
        "worktree",
        "add",
        "-qb",
        "topic/feature",
        linked.to_str().unwrap(),
    ]);
    history_fixture_git(
        &sandbox,
        &linked,
        &["commit", "--allow-empty", "-qm", "local only"],
    );
    let local_tip = git(&["rev-parse", "refs/heads/topic/feature"]);
    git(&["tag", "topic/feature"]);
    git(&["branch", "origin/topic/feature"]);
    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let list = get(
        router.clone(),
        &format!("/api/worktrees?cwd={}", url_encode(&repo.to_string_lossy())),
    )
    .await
    .json();
    assert!(list["branches"]
        .as_array()
        .unwrap()
        .contains(&json!("topic/feature")));
    assert!(list["remoteBranches"]
        .as_array()
        .unwrap()
        .contains(&json!("origin/topic/feature")));
    let delete = |reference: &str, force: bool| {
        let router = router.clone();
        let body = json!({"cwd": repo, "ref": reference, "action": "delete", "force": force});
        async move {
            call(
                router,
                "POST",
                "/api/git/ref-action",
                Some(&body.to_string()),
                &[],
            )
            .await
        }
    };
    let local = "refs/heads/topic/feature";
    let tracking = "refs/remotes/origin/topic/feature";
    assert_eq!(delete(local, true).await.status, StatusCode::BAD_REQUEST);
    assert!(linked.is_dir());
    assert_eq!(git(&["rev-parse", local]), local_tip);
    git(&["worktree", "remove", linked.to_str().unwrap()]);
    assert_eq!(delete(local, false).await.status, StatusCode::BAD_REQUEST);
    let removed = delete(local, true).await;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.text());
    assert_eq!(git(&["for-each-ref", "--format=%(refname)", local]), "");
    assert_eq!(git(&["rev-parse", tracking]), base);
    assert_eq!(remote_git(&["rev-parse", local]), base);
    git(&["branch", "topic/feature", &local_tip]);
    assert_eq!(delete(tracking, true).await.status, StatusCode::BAD_REQUEST);
    let removed = delete(tracking, false).await;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.text());
    assert_eq!(
        remote_git(&["for-each-ref", "--format=%(refname)", local]),
        ""
    );
    assert_eq!(git(&["rev-parse", local]), local_tip);
    assert_eq!(git(&["rev-parse", "refs/heads/origin/topic/feature"]), base);
    assert_eq!(git(&["rev-parse", "refs/tags/topic/feature"]), base);
    std::fs::remove_dir_all(sandbox).unwrap();
}

/// 共用差异区必须分别比较工作区、暂存区和历史快照，不从磁盘读取已删除的历史文件。
#[tokio::test]
async fn git_workspace_diff_keeps_compare_scopes_separate() {
    let sandbox = fixture_root("git-workspace-diff");
    let repo = sandbox.join("repo");
    let store = sandbox.join("store");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir(&store).unwrap();
    let git = |args: &[&str]| history_fixture_git(&sandbox, &repo, args);
    git(&["init", "-q", "-b", "main"]);
    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let endpoint = format!(
        "/api/git/workspace-diff?cwd={}",
        url_encode(&repo.to_string_lossy())
    );
    let name = "中文 [1].txt";
    let file = repo.join(name);
    // 与 Git 状态面板发出的 filePath 一致，避免 macOS /var 和 /private/var 的别名差异。
    let repository_root = PathBuf::from(git(&["rev-parse", "--show-toplevel"]));
    let absolute = url_encode(&repository_root.join(name).to_string_lossy());
    let relative = url_encode(name);
    let contents = |line: &str| {
        format!(
            "首行\n\n{}\n{line}\n{}\n末行\n",
            "上文\n".repeat(7).trim_end(),
            "下文\n".repeat(7).trim_end()
        )
    };
    let assert_full_context = |patch: &str| {
        let lines = patch.lines().collect::<Vec<_>>();
        assert_eq!(
            lines.iter().filter(|line| line.starts_with("@@ ")).count(),
            1
        );
        assert!(
            lines.contains(&" 首行") && lines.contains(&" ") && lines.contains(&" 末行"),
            "{patch}"
        );
    };
    std::fs::write(&file, contents("untracked")).unwrap();
    let unstaged = format!("{endpoint}&scope=unstaged&path={absolute}");
    let staged = format!("{endpoint}&scope=staged&path={absolute}");
    let untracked = get(router.clone(), &unstaged).await.json();
    assert!(
        untracked["patch"]
            .as_str()
            .is_some_and(|patch| patch.contains("+untracked")),
        "{untracked}"
    );
    git(&["add", "--", name]);
    let unborn = get(router.clone(), &staged).await.json();
    assert!(unborn["patch"].as_str().unwrap().contains("+untracked"));
    git(&["commit", "-qm", "root"]);
    let root = git(&["rev-parse", "HEAD"]);
    git(&["config", "diff.suppressBlankEmpty", "true"]);
    std::fs::write(&file, contents("indexed")).unwrap();
    git(&["add", "--", name]);
    std::fs::write(&file, contents("working tree")).unwrap();
    let answer = get(router.clone(), &unstaged).await.json();
    let patch = answer["patch"].as_str().unwrap();
    assert!(
        patch.contains("-indexed") && patch.contains("+working tree"),
        "{patch}"
    );
    assert_full_context(patch);
    let answer = get(router.clone(), &staged).await.json();
    let patch = answer["patch"].as_str().unwrap();
    assert!(
        patch.contains("-untracked")
            && patch.contains("+indexed")
            && !patch.contains("working tree"),
        "{patch}"
    );
    assert_full_context(patch);
    git(&["commit", "-qm", "update"]);
    let update = git(&["rev-parse", "HEAD"]);
    std::fs::remove_file(&file).unwrap();
    for (hash, added) in [(&root, "+untracked"), (&update, "+indexed")] {
        let detail = get(
            router.clone(),
            &format!("{endpoint}&scope=commit&path={relative}&hash={hash}"),
        )
        .await
        .json();
        let patch = detail["patch"].as_str().unwrap();
        assert!(patch.lines().any(|line| line == added), "{detail}");
        if hash == &update {
            assert_full_context(patch);
        } else {
            assert!(patch.lines().any(|line| line == "+首行"));
            assert!(patch.lines().any(|line| line == "+末行"));
        }
        assert_eq!(detail["oversized"], false);
    }
    // 即使只改一行，完整上下文超过上限也不能返回截断的文件。
    let large_context = "0123456789abcdef\n".repeat(16_000);
    std::fs::write(&file, format!("old\n{large_context}")).unwrap();
    git(&["add", "--", name]);
    std::fs::write(&file, format!("new\n{large_context}")).unwrap();
    assert_eq!(
        get(router.clone(), &unstaged).await.json(),
        json!({"patch": "", "oversized": true})
    );
    let forbidden = get(
        router,
        &format!("{endpoint}&scope=commit&path=..%2Foutside&hash={root}"),
    )
    .await;
    assert_eq!(forbidden.status, StatusCode::BAD_REQUEST);
    std::fs::remove_dir_all(sandbox).unwrap();
}

/// 提交人高亮以邮箱而非同名为准，普通历史、搜索和详情的标记一致。
#[tokio::test]
async fn git_history_identifies_own_commits_by_repository_email() {
    let sandbox = fixture_root("git-history-author");
    let repo = sandbox.join("repo");
    let store = sandbox.join("store");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir(&store).unwrap();
    let git = |args: &[&str]| history_fixture_git(&sandbox, &repo, args);
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.email", "ME@example.invalid"]);
    git(&[
        "commit",
        "--allow-empty",
        "-qm",
        "mine",
        "--author=同名 <me@example.invalid>",
    ]);
    let own = git(&["rev-parse", "HEAD"]);
    git(&[
        "commit",
        "--allow-empty",
        "-qm",
        "other",
        "--author=同名 <other@example.invalid>",
    ]);
    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let cwd = url_encode(&repo.to_string_lossy());
    let uri = format!("/api/git/history?cwd={cwd}");
    let plain = get(router.clone(), &uri).await.json();
    assert_eq!(plain["commits"][0]["author"], "同名");
    assert_eq!(plain["commits"][0]["isOwnAuthor"], false);
    assert_eq!(plain["commits"][1]["isOwnAuthor"], true);
    assert!(plain["commits"][1].get("authorEmail").is_none());
    let search = get(router.clone(), &format!("{uri}&subject=mine"))
        .await
        .json();
    assert_eq!(search["commits"][0]["isOwnAuthor"], true);
    let detail = get(
        router.clone(),
        &format!("/api/git/commit?cwd={cwd}&hash={own}"),
    )
    .await
    .json();
    assert_eq!(detail["isOwnAuthor"], true);
    git(&["config", "user.email", ""]);
    assert_eq!(
        get(router, &uri).await.json()["commits"][1]["isOwnAuthor"],
        false
    );
    std::fs::remove_dir_all(sandbox).unwrap();
}

/// 提交查询在所选引用内组合匹配 ID、摘要、提交人和界面显示的作者时间。
#[tokio::test]
async fn git_history_search_combines_criteria_in_the_selected_ref() {
    let sandbox = fixture_root("git-history-search");
    let repo = sandbox.join("repo");
    let store = sandbox.join("store");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir(&store).unwrap();
    let git = |args: &[&str]| history_fixture_git(&sandbox, &repo, args);
    git(&["init", "-q", "-b", "main"]);
    git(&[
        "commit",
        "--allow-empty",
        "-qm",
        "修复 [UI]",
        "--author=Élodie <test@example.invalid>",
        "--date=2024-05-01T12:00:00+08:00",
    ]);
    let match_id = git(&["rev-parse", "HEAD"]);
    git(&["tag", "first"]);
    git(&[
        "commit",
        "--allow-empty",
        "-qm",
        "无关摘要\n\n修复 [UI]",
        "--author=Élodie <test@example.invalid>",
        "--date=2024-05-01T04:00:00Z",
    ]);
    git(&[
        "commit",
        "--allow-empty",
        "-qm",
        "修复 [UI]",
        "--author=Élodie <test@example.invalid>",
        "--date=2024-05-02T00:00:00Z",
    ]);
    let last_id = git(&["rev-parse", "HEAD"]);
    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let uri = format!(
        "/api/git/history?cwd={}",
        url_encode(&repo.to_string_lossy())
    );
    let subject = url_encode("[ui]");
    let author = url_encode("ÉLODIE");
    let from = toiler_session::time::iso_to_ms("2024-05-01T04:00:00Z").unwrap() / 1000;
    let before = toiler_session::time::iso_to_ms("2024-05-02T00:00:00Z").unwrap() / 1000;
    let query = format!("{uri}&subject={subject}&author={author}&from={from}&before={before}");
    let filtered = get(router.clone(), &query).await.json();
    let commits = filtered["commits"].as_array().unwrap();
    assert_eq!(commits.len(), 1, "{filtered}");
    assert_eq!(commits[0]["hash"], match_id);
    let short_id = match_id[..8].to_ascii_uppercase();
    let match_hash = get(router.clone(), &format!("{query}&commitId={short_id}"))
        .await
        .json();
    assert_eq!(match_hash["commits"], filtered["commits"]);
    let tag_search = get(
        router.clone(),
        &format!("{uri}&ref=refs%2Ftags%2Ffirst&commitId={}", &last_id[..8]),
    )
    .await
    .json();
    assert_eq!(tag_search["commits"], json!([]));
    assert_eq!(tag_search["nextOffset"], Value::Null);
    assert_eq!(
        get(router.clone(), &format!("{uri}&commitId=XYZ"))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        get(router, &format!("{uri}&from={before}&before={from}"))
            .await
            .status,
        StatusCode::BAD_REQUEST
    );
    std::fs::remove_dir_all(sandbox).unwrap();
}

/// 点击加载更早的提交时，即使分支前进，也接着原来的提交图继续分页。
#[tokio::test]
async fn git_history_pagination_keeps_the_original_tip() {
    let sandbox = fixture_root("git-history-page");
    let repo = sandbox.join("repo");
    let store = sandbox.join("store");
    std::fs::create_dir(&repo).unwrap();
    std::fs::create_dir(&store).unwrap();
    let git = |args: &[&str]| history_fixture_git(&sandbox, &repo, args);
    git(&["init", "-q", "-b", "main"]);
    git(&["commit", "--allow-empty", "-qm", "root"]);
    let root = git(&["rev-parse", "HEAD"]);
    let tree = git(&["rev-parse", "HEAD^{tree}"]);
    let mut tip = root.clone();
    for number in 1..103 {
        let subject = if number == 101 {
            "ignore".to_owned()
        } else {
            format!("match {number}")
        };
        tip = git(&["commit-tree", &tree, "-p", &tip, "-m", &subject]);
    }
    git(&["update-ref", "HEAD", &tip]);
    let router = app_with_agent_dir(&store, &repo, Some(&store));
    let uri = format!(
        "/api/git/history?cwd={}",
        url_encode(&repo.to_string_lossy())
    );
    let first = get(router.clone(), &uri).await.json();
    assert_eq!(first["start"], tip);
    assert_eq!(first["nextOffset"], 100);
    let commits = first["commits"].as_array().unwrap();
    assert_eq!(commits.len(), 100);
    let search = get(router.clone(), &format!("{uri}&subject=match"))
        .await
        .json();
    assert_eq!(search["commits"].as_array().unwrap().len(), 100);
    assert_eq!(search["commits"][1]["subject"], "match 100");
    assert_eq!(search["nextOffset"], 100);
    git(&[
        "commit",
        "--allow-empty",
        "-qm",
        "match added after first page",
    ]);
    let search_next = get(
        router.clone(),
        &format!("{uri}&subject=match&start={tip}&offset=100"),
    )
    .await
    .json();
    let search_results = search_next["commits"].as_array().unwrap();
    assert_eq!(search_results.len(), 1);
    assert_eq!(search_results[0]["subject"], "match 1");
    assert_eq!(search_next["nextOffset"], Value::Null);
    let next = get(router, &format!("{uri}&start={tip}&offset=100"))
        .await
        .json();
    let following = next["commits"].as_array().unwrap();
    assert_eq!(following.len(), 3);
    assert_eq!(next["start"], tip);
    assert_eq!(next["nextOffset"], Value::Null);
    assert_eq!(following[0]["hash"], commits[99]["parents"][0]);
    assert_eq!(following[2]["hash"], root);
    std::fs::remove_dir_all(sandbox).unwrap();
}

#[tokio::test]
async fn worktree_selector_reports_sync_counts_for_the_current_checkout() {
    // 分支选择框依赖当前工作树的 branchSync，不能取主工作树的 HEAD。
    let sandbox = fixture_root("branch-sync");
    let store = sandbox.join("store");
    let repo = sandbox.join("repo");
    let linked = sandbox.join("linked");
    std::fs::create_dir(&store).unwrap();
    std::fs::create_dir(&repo).unwrap();
    let git = |cwd: &Path, args: &[&str]| {
        let output = std::process::Command::new("git")
            .current_dir(cwd)
            .args(["-c", "commit.gpgSign=false"])
            .args(args)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_CONFIG_GLOBAL", sandbox.join("gitconfig"))
            .env("GIT_AUTHOR_NAME", "test")
            .env("GIT_AUTHOR_EMAIL", "test@example.invalid")
            .env("GIT_COMMITTER_NAME", "test")
            .env("GIT_COMMITTER_EMAIL", "test@example.invalid")
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "git {args:?} 失败：{}",
            String::from_utf8_lossy(&output.stderr)
        );
    };
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["commit", "--allow-empty", "-qm", "base"]);
    let remote = sandbox.join("remote.git");
    git(&sandbox, &["init", "--bare", remote.to_str().unwrap()]);
    git(
        &repo,
        &["remote", "add", "origin", remote.to_str().unwrap()],
    );
    git(&repo, &["push", "-u", "origin", "main"]);
    git(
        &repo,
        &[
            "worktree",
            "add",
            "-qb",
            "feature",
            linked.to_str().unwrap(),
        ],
    );
    git(&repo, &["commit", "--allow-empty", "-qm", "main-only"]);
    git(&linked, &["commit", "--allow-empty", "-qm", "feature-only"]);
    git(&linked, &["branch", "--set-upstream-to=main"]);
    // 直接向裸仓库推送，避免写入被测仓库的 origin/main。
    git(
        &linked,
        &["push", remote.to_str().unwrap(), "HEAD:refs/heads/main"],
    );

    let router = app_with_agent_dir(&store, &sandbox, Some(&store));
    for (cwd, expected) in [
        (&repo, json!({ "ahead": 1, "behind": 1 })),
        (&linked, json!({ "ahead": 1, "behind": 1 })),
    ] {
        let url = format!("/api/worktrees?cwd={}", url_encode(&cwd.to_string_lossy()));
        let reply = get(router.clone(), &url).await;
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
        let body = reply.json();
        assert_eq!(body["isTopLevel"], true, "{body}");
        assert_eq!(body.get("branchSync"), Some(&expected), "{body}");
    }
    std::fs::remove_dir_all(sandbox).unwrap();
}

// ============================================================================
// 6) /api/skills —— 技能面板
// ============================================================================

#[tokio::test]
async fn skills_lists_project_skill_with_source_info() {
    // 前端 SkillsConfig 依赖：`GET /api/skills?cwd=` 的
    // `skills[].{name,description,filePath,baseDir,disableModelInvocation,sourceInfo}`、
    // `diagnostics[]`、`projectResourcesLoaded`。
    // 少任何一个字段，面板要么整块不渲染，要么所有技能都落到 Other 组。
    let root = fixture_root("skills");
    let store = fixture_root("skills-store");
    let skill_dir = root.join(".agents/skills/demo-skill");
    std::fs::create_dir_all(&skill_dir).unwrap();
    std::fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: demo-skill\ndescription: 测试用技能\ndisable-model-invocation: true\n---\n\n正文\n",
    )
    .unwrap();
    // 项目技能只在项目被信任时加载（见 routes/skills.rs 头部），先落一条信任决定。
    toiler_server::trust::TrustStore::at(store.join("trust.json"))
        .set(root.to_str().unwrap(), Some(true))
        .unwrap();

    let url = format!("/api/skills?cwd={}", url_encode(&root.to_string_lossy()));
    let reply = get(app_with_agent_dir(&store, &root, Some(&store)), &url).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());

    let body = reply.json();
    let skills = body["skills"].as_array().unwrap();
    let demo = skills
        .iter()
        .find(|s| s["name"] == "demo-skill")
        .unwrap_or_else(|| panic!("项目技能应出现在列表里：{body}"));

    assert_eq!(demo["description"], "测试用技能");
    assert_eq!(
        demo["disableModelInvocation"], true,
        "frontmatter 的开关要透传"
    );
    assert_eq!(
        demo["sourceInfo"]["source"], "project",
        "前端按 source 分 Project 组"
    );
    assert_eq!(demo["sourceInfo"]["scope"], "project");
    assert!(
        demo["filePath"]
            .as_str()
            .unwrap()
            .ends_with(".agents/skills/demo-skill/SKILL.md"),
        "{demo}"
    );
    assert!(
        demo["baseDir"].as_str().unwrap().ends_with("demo-skill"),
        "{demo}"
    );

    // `projectResourcesLoaded` 为 false 时前端禁用「Project」作用域按钮，所以只要布尔值。
    assert!(body["projectResourcesLoaded"].as_bool().is_some(), "{body}");
    assert!(body["diagnostics"].is_array(), "{body}");

    // 缺 cwd：pi 返回 400，而不是 200 空列表（避免前端把「参数丢了」当成「没技能」）。
    let missing = get(
        app_with_agent_dir(&store, &root, Some(&store)),
        "/api/skills",
    )
    .await;
    assert_eq!(
        missing.status,
        StatusCode::BAD_REQUEST,
        "{}",
        missing.text()
    );

    // 市场搜索从 skills.sh 取数；空查询先在本地校验，避免回归测试依赖外网。
    let search = call(
        app_with_agent_dir(&store, &root, Some(&store)),
        "POST",
        "/api/skills/search",
        Some("{\"query\":\"\"}"),
        &[],
    )
    .await;
    assert_eq!(search.status, StatusCode::BAD_REQUEST, "{}", search.text());
    assert!(search.json()["error"]
        .as_str()
        .unwrap()
        .contains("不能为空"));

    // 安装只接受 skills.sh 返回的 GitHub 标识，不接受任意 URL，避免回归测试下载网络。
    let install_body = format!(
        r#"{{"package":"https://github.com/a/b","scope":"global","cwd":"{}"}}"#,
        root.to_string_lossy()
    );
    let install = call(
        app_with_agent_dir(&store, &root, Some(&store)),
        "POST",
        "/api/skills/install",
        Some(&install_body),
        &[],
    )
    .await;
    assert_eq!(
        install.status,
        StatusCode::BAD_REQUEST,
        "{}",
        install.text()
    );
    assert!(install.json()["error"]
        .as_str()
        .unwrap()
        .contains("GitHub 技能"));

    let toggle = call(
        app_with_agent_dir(&store, &root, Some(&store)),
        "PATCH",
        "/api/skills",
        Some("{\"filePath\":\"/x/SKILL.md\",\"disableModelInvocation\":true}"),
        &[],
    )
    .await;
    assert_eq!(toggle.status, StatusCode::NOT_IMPLEMENTED);
}

#[tokio::test]
async fn skills_climb_to_git_root_and_stop_there() {
    // pi 的 `collectAncestorAgentsSkillDirs`：从 cwd 逐层向上找 `.agents/skills`，
    // 碰到 git 仓库根就停。所以「同一个仓库里共享」生效，「仓库外的父目录」不生效。
    let outer = fixture_root("skills-outer");
    let repo = outer.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    for (dir, name) in [
        (outer.join(".agents/skills"), "outside-skill"),
        (repo.join(".agents/skills"), "inside-skill"),
    ] {
        let skill_dir = dir.join(name);
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(
            skill_dir.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: 测试用技能\n---\n"),
        )
        .unwrap();
    }

    let store = fixture_root("skills-git-store");
    toiler_server::trust::TrustStore::at(store.join("trust.json"))
        .set(repo.to_str().unwrap(), Some(true))
        .unwrap();

    let url = format!("/api/skills?cwd={}", url_encode(&repo.to_string_lossy()));
    let body = get(app_with_agent_dir(&store, &repo, Some(&store)), &url)
        .await
        .json();
    let names: Vec<&str> = body["skills"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|skill| skill["name"].as_str())
        .collect();

    assert!(
        names.contains(&"inside-skill"),
        "git 根之内的项目技能要出现：{body}"
    );
    assert!(
        !names.contains(&"outside-skill"),
        "git 根之外的父目录技能不该出现：{body}"
    );
}

#[tokio::test]
async fn skills_hidden_when_project_untrusted() {
    // 未信任的项目：技能不列出，且 `projectResourcesLoaded=false`
    // ——前端据此禁用「Project」作用域按钮，语义必须与列表一致。
    let root = fixture_root("skills-untrusted");
    let skill_dir = root.join(".agents/skills/secret-skill");
    std::fs::create_dir_all(&skill_dir).unwrap();
    std::fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: secret-skill\ndescription: 未信任项目\n---\n",
    )
    .unwrap();

    let store = fixture_root("skills-untrusted-store");
    let url = format!("/api/skills?cwd={}", url_encode(&root.to_string_lossy()));
    let body = get(app_with_agent_dir(&store, &root, Some(&store)), &url)
        .await
        .json();

    assert_eq!(body["projectResourcesLoaded"], false, "{body}");
    let names: Vec<&str> = body["skills"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|skill| skill["name"].as_str())
        .collect();
    assert!(
        !names.contains(&"secret-skill"),
        "未信任的项目技能不加载：{body}"
    );
}

#[tokio::test]
async fn skills_come_from_project_root_not_cwd() {
    // 约定：项目技能放在 `$project/.agents/skills`。
    // 子目录里开会话时，仍然读**项目根**那一份；子目录自己的 `.agents/skills`
    // 不算（那是 cwd 级，不在约定里）。
    let outer = fixture_root("skills-root");
    let repo = outer.join("repo");
    std::fs::create_dir_all(repo.join(".git")).unwrap();
    let sub = repo.join("frontend/deep");
    std::fs::create_dir_all(&sub).unwrap();

    for (dir, name) in [
        (repo.join(".agents/skills"), "root-skill"),
        (sub.join(".agents/skills"), "subdir-skill"),
    ] {
        let skill_dir = dir.join(name);
        std::fs::create_dir_all(&skill_dir).unwrap();
        std::fs::write(
            skill_dir.join("SKILL.md"),
            format!("---\nname: {name}\ndescription: 测试用技能\n---\n"),
        )
        .unwrap();
    }

    let store = fixture_root("skills-root-store");
    toiler_server::trust::TrustStore::at(store.join("trust.json"))
        .set(repo.to_str().unwrap(), Some(true))
        .unwrap();

    let url = format!("/api/skills?cwd={}", url_encode(&sub.to_string_lossy()));
    let body = get(app_with_agent_dir(&store, &sub, Some(&store)), &url)
        .await
        .json();
    let names: Vec<&str> = body["skills"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|skill| skill["name"].as_str())
        .collect();

    assert!(
        names.contains(&"root-skill"),
        "cwd 在子目录时也要读项目根的技能：{body}"
    );
    assert!(
        !names.contains(&"subdir-skill"),
        "子目录自己的 .agents/skills 不属于项目约定：{body}"
    );

    let project = body["skills"]
        .as_array()
        .unwrap()
        .iter()
        .find(|skill| skill["name"] == "root-skill")
        .unwrap();
    assert_eq!(project["sourceInfo"]["scope"], "project");
}

// ============================================================================
// 7) /api/plugins —— 插件面板
// ============================================================================

/// 打一次 `POST /api/plugins`（body 是 JSON）。
async fn post_plugins(root: &Path, configs: &Path, body: Value) -> Reply {
    call(
        app_with_agent_dir(root, root, Some(configs)),
        "POST",
        "/api/plugins",
        Some(&body.to_string()),
        &[],
    )
    .await
}

/// 假的 npm：只做 toiler 真正会调用的两件事（install / uninstall），不碰网络。
/// 真 npm 在离线机器 / CI 上不可用，但这里要验证的是「命令怎么拼、settings 怎么落盘」。
#[cfg(unix)]
const FAKE_NPM: &str = r#"#!/usr/bin/env node
# 用 POSIX sh 模拟 npm 的版本探测和安装，不依赖本机 Node，也不联网。
if [ "$1" = "--version" ]; then
  echo 10.0.0
  exit 0
fi
# npm 必须使用插件专用缓存。
if [ -z "$npm_config_cache" ]; then
  echo "missing npm cache isolation" >&2
  exit 1
fi
mkdir -p "$npm_config_cache"
touch "$npm_config_cache/fake-cache-marker"

cmd=""
prefix=""
specs=""
while [ $# -gt 0 ]; do
  case "$1" in
    --prefix)
      prefix="$2"
      shift 2
      ;;
    -*)
      shift
      ;;
    *)
      if [ -z "$cmd" ]; then cmd="$1"; else specs="$specs $1"; fi
      shift
      ;;
  esac
done

for spec in $specs; do
  # 去掉末尾的 @version（`pkg@1.2.3` → `pkg`，`@scope/pkg@1.2.3` → `@scope/pkg`）。
  # 只在 `@` 之后不含 `/` 时才剪，避免把 `@scope/pkg` 的前导 @ 剪掉。
  name=$(printf '%s' "$spec" | sed -e 's/@[^/@]*$//')
  [ -z "$name" ] && continue
  target="$prefix/node_modules/$name"
  case "$cmd" in
    install)
      mkdir -p "$target/extensions"
      printf '{"name":"%s","version":"9.9.9"}' "$name" > "$target/package.json"
      printf 'export default {};' > "$target/extensions/entry.js"
      ;;
    uninstall)
      rm -rf "$target"
      ;;
  esac
done
echo "fake npm ok"
"#;

#[tokio::test]
async fn plugins_list_reports_configured_packages_and_install_state() {
    // 前端 PluginsConfig 依赖：`GET /api/plugins?cwd=` 的
    // `packages[].{source,scope,filtered,disabled,installedPath,packageName,version,
    // configuredVersion,counts,resources,status}`、`totals`、`diagnostics`、
    // `projectResourcesLoaded`。
    // 这条路由最初根本不存在：请求落到静态兜底拿到 404 `{"error":"Not found"}`，
    // 前端把这个 error 当成一条插件画在左侧列表里（就是「不显示已安装插件」）。
    let root = fixture_root("plugins");
    let agent = fixture_root("plugins-agent");
    // 生产的配置目录是 `<toilerHome>/configs`（见 paths.rs 的目录布局），
    // 路由按这个位置反推「插件安装根」= `<toilerHome>/plugins`。
    let configs = agent.join("configs");
    std::fs::create_dir_all(&configs).unwrap();

    // 带 `pi` 清单的包：清单声明了一个扩展入口。
    // 注意清单存在时**只**按清单字段收资源（与 pi 的 collectPackageResources 一致），
    // 所以这里故意再放一个技能目录，用来断言它**不**被算进去。
    let manifest_pkg = agent.join("plugins/npm/node_modules/@demo/plugin");
    std::fs::create_dir_all(manifest_pkg.join("dist")).unwrap();
    std::fs::create_dir_all(manifest_pkg.join("skills/ignored")).unwrap();
    std::fs::write(manifest_pkg.join("dist/extension.js"), "export default {};").unwrap();
    std::fs::write(
        manifest_pkg.join("skills/ignored/SKILL.md"),
        "---\nname: ignored\n---\n",
    )
    .unwrap();
    std::fs::write(
        manifest_pkg.join("package.json"),
        json!({
            "name": "@demo/plugin",
            "version": "1.2.3",
            "pi": { "extensions": ["./dist/extension.js"] }
        })
        .to_string(),
    )
    .unwrap();

    // 没有 `pi` 清单的包：按约定目录（skills/、prompts/…）收资源。
    let plain_pkg = agent.join("plugins/npm/node_modules/plain");
    std::fs::create_dir_all(plain_pkg.join("skills/demo")).unwrap();
    std::fs::create_dir_all(plain_pkg.join("prompts")).unwrap();
    std::fs::write(
        plain_pkg.join("skills/demo/SKILL.md"),
        "---\nname: demo\n---\n",
    )
    .unwrap();
    std::fs::write(plain_pkg.join("prompts/hello.md"), "hi").unwrap();
    std::fs::write(
        plain_pkg.join("package.json"),
        json!({ "name": "plain", "version": "0.1.0" }).to_string(),
    )
    .unwrap();

    std::fs::write(
        configs.join("settings.json"),
        json!({
            "packages": [
                "npm:@demo/plugin",
                "npm:plain",
                // 对象形态 + 四个空数组 = 用户禁用了它（pi 的 isDisabledPackage）
                { "source": "npm:off", "extensions": [], "skills": [], "prompts": [], "themes": [] },
                // 配置了但没装：要给出 warning，configuredVersion 取 `@` 之后的版本段
                "npm:absent@^2.0.0"
            ]
        })
        .to_string(),
    )
    .unwrap();
    // 未信任的项目里配一个包：pi 与 toiler 都**不**读项目 settings。
    std::fs::create_dir_all(root.join(".pi")).unwrap();
    std::fs::write(
        root.join(".pi/settings.json"),
        json!({ "packages": ["npm:project-only"] }).to_string(),
    )
    .unwrap();

    let url = format!("/api/plugins?cwd={}", url_encode(&root.to_string_lossy()));
    let reply = get(app_with_agent_dir(&root, &root, Some(&configs)), &url).await;
    assert_eq!(reply.status, StatusCode::OK, "{}", reply.text());
    let body = reply.json();

    let packages = body["packages"].as_array().unwrap();
    assert_eq!(packages.len(), 4, "项目未信任时不列项目包：{body}");
    assert_eq!(
        body["projectResourcesLoaded"], false,
        "未信任时前端要禁用 Project 作用域"
    );

    let demo = packages
        .iter()
        .find(|pkg| pkg["source"] == "npm:@demo/plugin")
        .unwrap_or_else(|| panic!("已安装的包要出现在列表里：{body}"));
    assert_eq!(demo["scope"], "global", "pi 内部叫 user，对外是 global");
    assert_eq!(demo["filtered"], false, "字符串条目不是 filtered");
    assert_eq!(demo["disabled"], false);
    assert_eq!(demo["packageName"], "@demo/plugin");
    assert_eq!(demo["version"], "1.2.3");
    assert_eq!(demo["status"], "loaded", "有资源就是 loaded：{demo}");
    assert_eq!(demo["counts"]["extensions"], 1);
    assert_eq!(demo["counts"]["skills"], 0, "有清单时不回退约定目录");
    let resource = &demo["resources"][0];
    assert_eq!(resource["kind"], "extension");
    assert_eq!(
        resource["name"], "extension",
        "去掉扩展名（index.ts 才取目录名）"
    );
    assert_eq!(resource["relativePath"], "dist/extension.js");
    assert!(
        demo["installedPath"]
            .as_str()
            .unwrap()
            .ends_with("plugins/npm/node_modules/@demo/plugin"),
        "{demo}"
    );

    let plain = packages
        .iter()
        .find(|pkg| pkg["source"] == "npm:plain")
        .unwrap_or_else(|| panic!("约定目录形态的包也要列出来：{body}"));
    assert_eq!(plain["counts"]["skills"], 1);
    assert_eq!(plain["counts"]["prompts"], 1);
    assert_eq!(plain["resources"][0]["kind"], "skill");
    assert_eq!(plain["resources"][0]["name"], "demo", "SKILL.md 取目录名");

    let off = packages
        .iter()
        .find(|pkg| pkg["source"] == "npm:off")
        .unwrap();
    assert_eq!(off["filtered"], true);
    assert_eq!(off["disabled"], true);
    assert_eq!(off["status"], "disabled", "禁用优先于其它状态：{off}");

    let absent = packages
        .iter()
        .find(|pkg| pkg["source"] == "npm:absent@^2.0.0")
        .unwrap();
    assert_eq!(absent["status"], "missing");
    assert_eq!(absent["configuredVersion"], "^2.0.0");
    assert!(
        absent.get("installedPath").is_none(),
        "没安装就不该有 installedPath 键（pi 的 JSON.stringify 会丢掉 undefined）：{absent}"
    );

    // 每个未安装的包两条 warning（pi 的 resolve 与列表各一条），文案逐字一致。
    let diagnostics = body["diagnostics"].as_array().unwrap();
    let messages: Vec<&str> = diagnostics
        .iter()
        .filter_map(|item| item["message"].as_str())
        .collect();
    assert_eq!(
        messages
            .iter()
            .filter(|m| **m == "Package is configured but not installed yet.")
            .count(),
        2,
        "{body}"
    );
    assert_eq!(
        messages
            .iter()
            .filter(|m| **m == "Configured package path was not found.")
            .count(),
        2,
        "{body}"
    );

    assert_eq!(
        body["totals"]["extensions"], 1,
        "totals 只统计包内资源：{body}"
    );
    assert_eq!(body["totals"]["skills"], 1);
    assert_eq!(body["totals"]["prompts"], 1);
    assert_eq!(body["totals"]["themes"], 0);

    // 信任之后项目包才出现，且作用域是 project。
    toiler_server::trust::TrustStore::at(configs.join("trust.json"))
        .set(root.to_str().unwrap(), Some(true))
        .unwrap();
    let trusted = get(app_with_agent_dir(&root, &root, Some(&configs)), &url)
        .await
        .json();
    assert_eq!(trusted["projectResourcesLoaded"], true, "{trusted}");
    assert!(
        trusted["packages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|pkg| pkg["source"] == "npm:project-only" && pkg["scope"] == "project"),
        "信任后项目包要出现：{trusted}"
    );

    // 缺 cwd：与 pi 一致返回 400（否则前端会把「参数丢了」当成「没有插件」）。
    let missing = get(
        app_with_agent_dir(&root, &root, Some(&configs)),
        "/api/plugins",
    )
    .await;
    assert_eq!(
        missing.status,
        StatusCode::BAD_REQUEST,
        "{}",
        missing.text()
    );

    // POST 的校验分支（真正装包的那条见下一个用例）：前端会把 error 原文画在面板上，
    // 所以状态码和文案都要能直接看懂。
    let no_cwd = post_plugins(
        &root,
        &configs,
        json!({"action": "install", "source": "npm:x"}),
    )
    .await;
    assert_eq!(no_cwd.status, StatusCode::BAD_REQUEST, "{}", no_cwd.text());
    assert_eq!(no_cwd.json()["error"], "cwd required");

    let no_action = post_plugins(&root, &configs, json!({"cwd": root.to_str().unwrap()})).await;
    assert_eq!(
        no_action.status,
        StatusCode::BAD_REQUEST,
        "{}",
        no_action.text()
    );
    assert_eq!(no_action.json()["error"], "action required");

    let unknown = post_plugins(
        &root,
        &configs,
        json!({"cwd": root.to_str().unwrap(), "action": "explode", "source": "npm:x"}),
    )
    .await;
    assert_eq!(
        unknown.status,
        StatusCode::BAD_REQUEST,
        "{}",
        unknown.text()
    );
    assert!(unknown.json()["error"]
        .as_str()
        .unwrap()
        .contains("Unsupported action: explode"));

    let no_source = post_plugins(
        &root,
        &configs,
        json!({"cwd": root.to_str().unwrap(), "action": "install"}),
    )
    .await;
    assert_eq!(
        no_source.status,
        StatusCode::BAD_REQUEST,
        "{}",
        no_source.text()
    );
    assert_eq!(no_source.json()["error"], "source required");

    // PluginsConfig 通过该路由提交目录搜索；无效输入应在联网前被拒绝。
    let catalog = get(
        app_with_agent_dir(&root, &root, Some(&configs)),
        &format!("/api/plugins/catalog?q={}&from=0&size=50", "x".repeat(201)),
    )
    .await;
    assert_eq!(
        catalog.status,
        StatusCode::BAD_REQUEST,
        "{}",
        catalog.text()
    );
    assert!(catalog.json()["error"].is_string());
}

#[cfg(unix)]
#[tokio::test]
// 串行锁跨 await 持有是故意的：这些测试都在各自的 tokio runtime 线程上 block_on，
// 持锁方不会被别人的 lock() 卡住（不会被反过来等待），而 `TOILER_AGENT_DIR` 这类
// 进程级变量必须整段互斥。
#[allow(clippy::await_holding_lock)]
async fn plugins_install_update_remove_run_local_npm_and_persist_settings() {
    // 前端 PluginsConfig 的写操作依赖本机 npm，找不到 npm 时要明确提示。
    use std::os::unix::fs::PermissionsExt;

    let _env = env_guard();
    let root = fixture_root("plugins-npm");
    let agent = fixture_root("plugins-npm-agent");
    let configs = agent.join("configs");
    std::fs::create_dir_all(&configs).unwrap();
    std::fs::write(
        configs.join("settings.json"),
        json!({ "packages": [], "defaultProvider": "keep-me" }).to_string(),
    )
    .unwrap();

    let bin = agent.join("bin");
    std::fs::create_dir_all(&bin).unwrap();
    let npm = bin.join("npm");
    // 模拟 Finder 下按绝对路径发现 npm：它必须从子进程 PATH 找到同目录的 node。
    let node = bin.join("node");
    std::fs::write(
        &node,
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo v22.10.0; else exec /bin/sh \"$@\"; fi\n",
    )
    .unwrap();
    std::fs::set_permissions(&node, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::fs::write(&npm, FAKE_NPM).unwrap();
    std::fs::set_permissions(&npm, std::fs::Permissions::from_mode(0o755)).unwrap();
    std::env::set_var("TOILER_NPM", &npm);

    // 项目作用域要先信任项目（这里 trust.json 还没写）：否则一个刚 clone 的仓库
    // 就能靠 `.pi/settings.json` 决定装什么。注意「需要信任」的前提是项目里已经有
    // 需要信任的资源（`trust.rs` 的 TRUST_REQUIRING），所以先落一个 `.pi/settings.json`。
    let project_settings = root.join(".pi").join("settings.json");
    std::fs::create_dir_all(project_settings.parent().unwrap()).unwrap();
    std::fs::write(&project_settings, json!({ "packages": [] }).to_string()).unwrap();
    let untrusted = post_plugins(
        &root,
        &configs,
        json!({
            "cwd": root.to_str().unwrap(),
            "action": "install",
            "source": "npm:x",
            "scope": "project",
        }),
    )
    .await;
    assert_eq!(
        untrusted.status,
        StatusCode::FORBIDDEN,
        "{}",
        untrusted.text()
    );
    assert!(
        untrusted.json()["error"]
            .as_str()
            .unwrap()
            .contains("must be trusted"),
        "{}",
        untrusted.text()
    );
    assert_eq!(
        read_settings_file(&project_settings)["packages"],
        json!([]),
        "被拒绝的安装不能改动项目 settings"
    );

    let read_settings = || -> Value { read_settings_file(&configs.join("settings.json")) };
    let source = "npm:pi-mcp-adapter@^1.0.0";

    // ---- install：npm 装到 <toilerHome>/plugins/npm，并把条目写进 settings.json
    let installed = post_plugins(
        &root,
        &configs,
        json!({
            "cwd": root.to_str().unwrap(),
            "action": "install",
            "source": source,
            "scope": "global",
        }),
    )
    .await;
    assert_eq!(installed.status, StatusCode::OK, "{}", installed.text());
    let body = installed.json();
    let package = body["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|pkg| pkg["source"] == source)
        .unwrap_or_else(|| panic!("装完要出现在列表里：{body}"));
    assert_eq!(
        package["status"], "loaded",
        "假 npm 也写了 extensions/entry.js"
    );
    assert_eq!(package["version"], "9.9.9", "版本来自已装包的 package.json");
    assert!(
        package["installedPath"]
            .as_str()
            .unwrap()
            .ends_with("plugins/npm/node_modules/pi-mcp-adapter"),
        "全局安装根是 <toilerHome>/plugins/npm：{package}"
    );
    assert!(
        agent
            .join("plugins/npm/node_modules/pi-mcp-adapter/package.json")
            .is_file(),
        "包要真的落到磁盘上"
    );
    let settings = read_settings();
    assert_eq!(settings["packages"][0], source);
    assert!(
        agent
            .join("plugins/npm/.npm-cache/fake-cache-marker")
            .is_file(),
        "插件安装应使用自己的 npm 缓存，不应读写用户 ~/.npm"
    );
    assert_eq!(
        settings["defaultProvider"], "keep-me",
        "写 packages 不能丢掉 settings.json 的其它键"
    );
    assert!(
        configs.join("settings.json").is_file(),
        "settings.json 路径不能变"
    );

    // ---- install 是幂等的：同一个包再装一次不会出现两条
    let again = post_plugins(
        &root,
        &configs,
        json!({
            "cwd": root.to_str().unwrap(),
            "action": "install",
            "source": source,
            "scope": "global",
        }),
    )
    .await;
    assert_eq!(again.status, StatusCode::OK, "{}", again.text());
    assert_eq!(read_settings()["packages"].as_array().unwrap().len(), 1);

    // ---- update：从详情页更新未钉死版本的包，应重新调用 npm 并保留配置原样。
    let manifest = agent.join("plugins/npm/node_modules/pi-mcp-adapter/package.json");
    std::fs::write(&manifest, r#"{"name":"pi-mcp-adapter","version":"1.0.0"}"#).unwrap();
    let updated = post_plugins(
        &root,
        &configs,
        json!({"cwd": root.to_str().unwrap(), "action": "update", "source": source}),
    )
    .await;
    assert_eq!(updated.status, StatusCode::OK, "{}", updated.text());
    assert_eq!(updated.json()["packages"][0]["version"], "9.9.9");
    assert_eq!(read_settings()["packages"], json!([source]));

    // ---- disable / enable：只改 settings.json 的条目形态，不碰磁盘
    let disabled = post_plugins(
        &root,
        &configs,
        json!({"cwd": root.to_str().unwrap(), "action": "disable", "source": source}),
    )
    .await;
    assert_eq!(disabled.status, StatusCode::OK, "{}", disabled.text());
    let disabled_body = disabled.json();
    let disabled_pkg = disabled_body["packages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|pkg| pkg["source"] == source)
        .unwrap();
    assert_eq!(disabled_pkg["disabled"], true);
    assert_eq!(disabled_pkg["status"], "disabled");
    assert_eq!(settings["packages"].as_array().unwrap().len(), 1);
    let settings_after_disable = read_settings();
    assert_eq!(settings_after_disable["packages"][0]["source"], source);
    assert_eq!(
        settings_after_disable["packages"][0]["extensions"],
        json!([])
    );

    let enabled = post_plugins(
        &root,
        &configs,
        json!({"cwd": root.to_str().unwrap(), "action": "enable", "source": source}),
    )
    .await;
    assert_eq!(enabled.status, StatusCode::OK, "{}", enabled.text());
    assert_eq!(
        enabled.json()["packages"][0]["disabled"],
        false,
        "{}",
        enabled.text()
    );
    assert_eq!(
        read_settings()["packages"][0],
        source,
        "启用后回到字符串形态"
    );

    // ---- remove：npm uninstall + 从 settings 删除条目
    let removed = post_plugins(
        &root,
        &configs,
        json!({"cwd": root.to_str().unwrap(), "action": "remove", "source": source}),
    )
    .await;
    assert_eq!(removed.status, StatusCode::OK, "{}", removed.text());
    assert!(
        removed.json()["packages"].as_array().unwrap().is_empty(),
        "{}",
        removed.text()
    );
    assert_eq!(read_settings()["packages"], json!([]));
    assert!(
        !agent
            .join("plugins/npm/node_modules/pi-mcp-adapter")
            .exists(),
        "卸载要真的删掉目录"
    );

    // ---- 找不到 npm：给一句能看懂的中文提示（不是 spawn ENOENT）
    std::env::set_var("TOILER_NPM", "/nonexistent/npm");
    let missing = post_plugins(
        &root,
        &configs,
        json!({
            "cwd": root.to_str().unwrap(),
            "action": "install",
            "source": "npm:pi-mcp-adapter",
            "scope": "global",
        }),
    )
    .await;
    assert_eq!(
        missing.status,
        StatusCode::INTERNAL_SERVER_ERROR,
        "{}",
        missing.text()
    );
    assert!(
        missing.json()["error"].as_str().unwrap().contains("npm"),
        "{}",
        missing.text()
    );

    std::env::remove_var("TOILER_NPM");
}

/// 系统提示词：pi 的分节结构 + `get_state.systemPrompt`。
///
/// 前端「系统提示词」面板读的就是 `state.systemPrompt`
/// （`hooks/useAgentSession.ts` 的 `setSystemPrompt(state.systemPrompt)`，
/// `AppShell.tsx` 里 `systemPrompt === null` 时渲染「系统提示词尚未加载」）。
/// 这一项以前没返回，面板永远停在未加载；提示词本身也只有一句话，
/// 模型既看不到工具清单与行为准则，也读不到项目的 AGENTS.md。
#[tokio::test]
// 串行锁跨 await 持有是故意的：这些测试都在各自的 tokio runtime 线程上 block_on，
// 持锁方不会被别人的 lock() 卡住（不会被反过来等待），而 `TOILER_AGENT_DIR` 这类
// 进程级变量必须整段互斥。
#[allow(clippy::await_holding_lock)]
async fn system_prompt_has_pi_sections_and_get_state_exposes_it() {
    let _env = env_guard();
    let root = fixture_root("prompt");
    let agent_dir = fixture_root("prompt-agent");
    let project = fixture_root("prompt-project");
    std::fs::write(
        project.join("AGENTS.md"),
        "# 项目约定\n\n改代码前先跑 cargo test。\n",
    )
    .unwrap();

    // 全局 AGENTS.md 从 toiler 自己的 agent 目录发现，这里指到临时目录，
    // 免得用户的 `~/.agents/toiler/AGENTS.md` 混进断言。
    let previous = std::env::var("TOILER_AGENT_DIR").ok();
    std::env::set_var("TOILER_AGENT_DIR", &agent_dir);

    let cwd = project.to_string_lossy().to_string();
    let dir = root.join(toiler_session::session_directory_name(&cwd));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(toiler_session::session_file_name(1794292904431, "sess-a")),
        format!(
            "{{\"type\":\"session\",\"version\":3,\"id\":\"sess-a\",\"timestamp\":\"2026-11-10T06:41:44.431Z\",\"cwd\":{}}}\n",
            serde_json::to_string(&cwd).unwrap()
        ),
    )
    .unwrap();

    let router = app_with_two_models(&root, &project, &agent_dir);

    // 中文界面：前端打开会话就发这一条，并用返回值刷新面板
    let zh = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"set_ui_locale","locale":"zh-CN"}"#),
        &[],
    )
    .await;
    assert_eq!(zh.status, StatusCode::OK, "{}", zh.text());
    let prompt = zh.json()["data"]["systemPrompt"]
        .as_str()
        .expect("set_ui_locale 必须返回 systemPrompt")
        .to_string();
    assert!(
        prompt.starts_with("<role>\n你是运行在 toiler 编程代理框架中的专业编程助手，以首席工程师标准工作；始终使用简体中文回复，除非用户明确要求其他语言。\n</role>\n\n"),
        "role 不对：{prompt}"
    );
    assert!(prompt.contains("<tools>\n- read: 读取文件内容"), "{prompt}");
    assert!(prompt.contains("- bash: 执行 bash 命令"), "{prompt}");
    assert!(prompt.contains("<rules>\n- 使用 read 查看文件"), "{prompt}");
    assert!(prompt.contains("- 回答应简洁明了"), "{prompt}");
    assert!(
        prompt.ends_with(&format!("<cwd>\n{cwd}\n</cwd>")),
        "cwd 之后不应再有独立的语言规则：{prompt}"
    );
    // AGENTS.md：有 read 工具时只给路径，不内联正文
    assert!(prompt.contains("<project_context>"), "{prompt}");
    assert!(prompt.contains(&format!("- {cwd}/AGENTS.md")), "{prompt}");
    assert!(
        !prompt.contains("改代码前先跑 cargo test"),
        "有 read 时应压成路径：{prompt}"
    );

    // `get_state` 必须是同一份：面板显示得等于真正发出去的那份
    let state = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"get_state"}"#),
        &[],
    )
    .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.text());
    let reported = state.json()["data"]["systemPrompt"].clone();
    assert_eq!(reported, Value::String(prompt.clone()), "{}", state.text());

    // 切回英文：同一套结构，文案换成英文，语言指令也跟着换
    let en = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"set_ui_locale","locale":"en"}"#),
        &[],
    )
    .await;
    assert_eq!(en.status, StatusCode::OK, "{}", en.text());
    let english = en.json()["data"]["systemPrompt"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        english.starts_with("<role>\nYou are an expert coding assistant"),
        "{english}"
    );
    assert!(english.contains("- read: Read file contents"), "{english}");
    assert!(
        english.contains("always reply in English unless the user explicitly asks for another language.\n</role>\n\n<tools>"),
        "{english}"
    );
    assert!(english.ends_with("</cwd>"), "{english}");

    // 工具清单：`get_tools` 是工具预设面板的数据源（`getPresetFromTools`），
    // 之前没实现时面板拿不到任何工具。
    let listed = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"get_tools"}"#),
        &[],
    )
    .await;
    assert_eq!(listed.status, StatusCode::OK, "{}", listed.text());
    let tools = listed.json()["data"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(tools.len(), 10, "{}", listed.text());
    assert!(
        tools.iter().all(|tool| tool["active"] == true),
        "新会话默认全部启用：{}",
        listed.text()
    );

    // 切到只读预设：提示词的 `<tools>` 段必须跟着变，不能还列着 bash/edit/write
    let preset = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"set_tools","toolNames":["read","grep","find","ls"]}"#),
        &[],
    )
    .await;
    assert_eq!(preset.status, StatusCode::OK, "{}", preset.text());
    let narrowed = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"get_tools"}"#),
        &[],
    )
    .await;
    let active: Vec<String> = narrowed.json()["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|tool| tool["active"] == true)
        .map(|tool| tool["name"].as_str().unwrap().to_string())
        .collect();
    // 桌面工具（system_time / task_progress / ask_user）不受预设控制：
    // pi 的 `set_tools` 用 `withExtensionTools` 把它们加回激活集合。
    assert_eq!(
        active,
        vec![
            "read",
            "grep",
            "find",
            "ls",
            "system_time",
            "task_progress",
            "ask_user"
        ]
    );

    let narrowed_state = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"get_state"}"#),
        &[],
    )
    .await
    .json();
    let narrowed_prompt = narrowed_state["data"]["systemPrompt"].as_str().unwrap();
    assert!(narrowed_prompt.contains("- read: Read file contents"));
    assert!(!narrowed_prompt.contains("- bash:"), "{narrowed_prompt}");
    assert!(!narrowed_prompt.contains("- edit:"), "{narrowed_prompt}");
    // `read` 还在，AGENTS.md 依旧压成路径
    assert!(narrowed_prompt.contains("<project_context>"));

    match previous {
        Some(value) => std::env::set_var("TOILER_AGENT_DIR", value),
        None => std::env::remove_var("TOILER_AGENT_DIR"),
    }
    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
    std::fs::remove_dir_all(&project).ok();
}

/// 新会话按前端的工具预设初始化，且提示词里的「用 bash 做 ls/rg/find」准则
/// 只在没有 grep/find/ls 时出现（pi 的 `buildRules`）。
///
/// 前端 `ensureNewSession` 会带 `toolNames`（`getToolNamesForPreset`，默认
/// `read/bash/edit/write`）。以前 `/api/agent/new` 忽略它，会话总是 7 个工具全开，
/// 设置页选的预设形同虚设，pi 那条条件准则也永远不会出现。
#[tokio::test]
// 串行锁跨 await 持有是故意的：这些测试都在各自的 tokio runtime 线程上 block_on，
// 持锁方不会被别人的 lock() 卡住（不会被反过来等待），而 `TOILER_AGENT_DIR` 这类
// 进程级变量必须整段互斥。
#[allow(clippy::await_holding_lock)]
async fn new_session_honours_tool_names_and_bash_rule() {
    let _env = env_guard();
    let root = fixture_root("newtools");
    let agent_dir = fixture_root("newtools-agent");
    let project = fixture_root("newtools-project");
    let previous = std::env::var("TOILER_AGENT_DIR").ok();
    std::env::set_var("TOILER_AGENT_DIR", &agent_dir);
    let router = app_with_two_models(&root, &project, &agent_dir);

    let body = json!({
        "cwd": project.to_string_lossy(),
        "type": "ensure_session",
        "toolNames": ["read", "bash", "edit", "write"],
        "uiLocale": "zh-CN",
    })
    .to_string();
    let created = call(
        router.clone(),
        "POST",
        "/api/agent/new",
        Some(body.as_str()),
        &[],
    )
    .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    let sid = created.json()["sessionId"].as_str().unwrap().to_string();

    let listed = call(
        router.clone(),
        "POST",
        &format!("/api/agent/{sid}"),
        Some(r#"{"type":"get_tools"}"#),
        &[],
    )
    .await;
    let active: Vec<String> = listed.json()["data"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|tool| tool["active"] == true)
        .map(|tool| tool["name"].as_str().unwrap().to_string())
        .collect();
    assert_eq!(
        active,
        vec![
            "read",
            "bash",
            "edit",
            "write",
            "system_time",
            "task_progress",
            "ask_user"
        ]
    );

    let state = call(
        router.clone(),
        "POST",
        &format!("/api/agent/{sid}"),
        Some(r#"{"type":"get_state"}"#),
        &[],
    )
    .await;
    let prompt = state.json()["data"]["systemPrompt"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(
        prompt.contains("- 使用 bash 执行 ls、rg、find 等文件操作"),
        "{prompt}"
    );
    assert!(!prompt.contains("- grep:"), "{prompt}");

    // 切到 full 预设：grep/find/ls 回来了，那条准则就必须消失（不重复给建议）
    let full = call(
        router.clone(),
        "POST",
        &format!("/api/agent/{sid}"),
        Some(
            r#"{"type":"set_tools","toolNames":["bash","read","edit","write","grep","find","ls"]}"#,
        ),
        &[],
    )
    .await;
    assert_eq!(full.status, StatusCode::OK, "{}", full.text());
    let wide = call(
        router.clone(),
        "POST",
        &format!("/api/agent/{sid}"),
        Some(r#"{"type":"get_state"}"#),
        &[],
    )
    .await;
    let wide_prompt = wide.json()["data"]["systemPrompt"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(wide_prompt.contains("- grep:"), "{wide_prompt}");
    assert!(
        !wide_prompt.contains("ls、rg、find"),
        "有专用搜索工具时不该再让模型用 bash：{wide_prompt}"
    );

    match previous {
        Some(value) => std::env::set_var("TOILER_AGENT_DIR", value),
        None => std::env::remove_var("TOILER_AGENT_DIR"),
    }
    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
    std::fs::remove_dir_all(&project).ok();
}

/// 系统提示词的 `<skills>` 段：**名称 + 说明 + 绝对路径**都要在里面。
///
/// 这是曾经完全缺失的一节：`compose()` 只产出 tools / rules / project_context /
/// cwd 四段，而 `AgentHarnessResources.skills` 也从未被填过，于是用户在技能面板
/// 里看到一堆启用的技能，模型的系统提示词里却一个都不提 —— 它永远不知道该去哪里
/// 读这些技能。两个消费方现在共用 `crate::skills` 的扫描结果，面板与提示词
/// 不会再分叉。
#[tokio::test]
// 串行锁跨 await 持有是故意的（同其余改 `TOILER_AGENT_DIR` 的用例）。
#[allow(clippy::await_holding_lock)]
async fn system_prompt_lists_skills_with_name_description_and_path() {
    let _env = env_guard();
    let root = fixture_root("promptskills");
    let agent_dir = fixture_root("promptskills-agent");
    let project = fixture_root("promptskills-project");

    // 名字取成本机不会存在的串，避免用户的 `~/.agents/skills` 混进断言。
    let visible = project.join(".agents/skills/toiler-prompt-demo");
    std::fs::create_dir_all(&visible).unwrap();
    std::fs::write(
        visible.join("SKILL.md"),
        "---\nname: toiler-prompt-demo\ndescription: 演示提示词里的技能段\n---\n\n正文\n",
    )
    .unwrap();
    let dormant = project.join(".agents/skills/toiler-prompt-dormant");
    std::fs::create_dir_all(&dormant).unwrap();
    std::fs::write(
        dormant.join("SKILL.md"),
        "---\nname: toiler-prompt-dormant\ndescription: 不该进提示词\ndisable-model-invocation: true\n---\n",
    )
    .unwrap();

    // 项目技能只在项目被信任时加载（与 `/api/skills` 的 projectResourcesLoaded 同源）。
    toiler_server::trust::TrustStore::at(agent_dir.join("trust.json"))
        .set(project.to_str().unwrap(), Some(true))
        .unwrap();

    let cwd = project.to_string_lossy().to_string();
    let dir = root.join(toiler_session::session_directory_name(&cwd));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(toiler_session::session_file_name(1794292904441, "sess-skills")),
        format!(
            "{{\"type\":\"session\",\"version\":3,\"id\":\"sess-skills\",\"timestamp\":\"2026-11-10T06:41:44.441Z\",\"cwd\":{}}}\n",
            serde_json::to_string(&cwd).unwrap()
        ),
    )
    .unwrap();

    let router = app_with_two_models(&root, &project, &agent_dir);
    let zh = call(
        router.clone(),
        "POST",
        "/api/agent/sess-skills",
        Some(r#"{"type":"set_ui_locale","locale":"zh-CN"}"#),
        &[],
    )
    .await;
    assert_eq!(zh.status, StatusCode::OK, "{}", zh.text());
    let prompt = zh.json()["data"]["systemPrompt"]
        .as_str()
        .expect("set_ui_locale 必须返回 systemPrompt")
        .to_string();

    assert!(prompt.contains("<skills>"), "技能段缺失：{prompt}");
    assert!(prompt.contains("toiler-prompt-demo"), "{prompt}");
    assert!(
        prompt.contains("演示提示词里的技能段"),
        "技能说明要进提示词：{prompt}"
    );
    assert!(
        prompt.contains(&format!(
            "文件：{}/.agents/skills/toiler-prompt-demo/SKILL.md",
            project.display()
        )),
        "要给绝对路径，模型才能 read：{prompt}"
    );
    // `disable-model-invocation: true` 的技能不进提示词（仍可 `/skill:` 显式调用）。
    assert!(!prompt.contains("toiler-prompt-dormant"), "{prompt}");

    // 切到英文：同一套结构，文案换成英文。
    let en = call(
        router.clone(),
        "POST",
        "/api/agent/sess-skills",
        Some(r#"{"type":"set_ui_locale","locale":"en"}"#),
        &[],
    )
    .await;
    let english = en.json()["data"]["systemPrompt"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(english.contains("<skills>"), "{english}");
    assert!(english.contains("toiler-prompt-demo"), "{english}");
    assert!(english.contains("read its file in full"), "{english}");

    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
    std::fs::remove_dir_all(&project).ok();
}

/// 系统提示词的**分节行形状**：前端「系统提示词」面板按行切分节
/// （`lib/prompt-sections.ts` 的 `splitPromptSections`），前提是每个块的
/// 开标签与闭标签各自独占整个一行。
///
/// 面板不能用 Markdown 渲染：区块边界就是 `<tools>` / `<rules>` 这些标签，
/// 交给 Markdown 渲染器会被当成真 HTML、标签在视图里消失；所以它自己按行切。
/// 而切分器只认「整行就是 `<tag>`」——一旦 `compose()` 改成
/// `<tools>- read: …` 这种同行形式，或把缩进/前缀带进标签行，面板会静默退到
/// 「原文」视图（一份大卡片），不报任何错。这条用例守住那个前提。
#[tokio::test]
// 串行锁跨 await 持有是故意的（同其余改 `TOILER_AGENT_DIR` 的用例）。
#[allow(clippy::await_holding_lock)]
async fn system_prompt_tags_own_their_lines_for_the_panel() {
    let _env = env_guard();
    let root = fixture_root("promptlines");
    let agent_dir = fixture_root("promptlines-agent");
    let project = fixture_root("promptlines-project");
    std::fs::write(
        project.join("AGENTS.md"),
        "# 项目约定\n\n改代码前先跑 cargo test。\n",
    )
    .unwrap();
    let previous = std::env::var("TOILER_AGENT_DIR").ok();
    std::env::set_var("TOILER_AGENT_DIR", &agent_dir);

    // 必须先把周目写好，而且 cwd 必须指向临时项目：
    // · `set_ui_locale` 走的是「已经打开的周目」那条路径，内存里现开一个会话时
    //   它不返回 systemPrompt；
    // · `write_session` 固定写 `/tmp/demo`，那里没有 AGENTS.md，
    //   `<project_context>` 段就不会出现，断言会白跑一遍。
    let cwd = project.to_string_lossy().to_string();
    let dir = root.join(toiler_session::session_directory_name(&cwd));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(toiler_session::session_file_name(1794292904431, "sess-a")),
        format!(
            "{{\"type\":\"session\",\"version\":3,\"id\":\"sess-a\",\"timestamp\":\"2026-11-10T06:41:44.431Z\",\"cwd\":{}}}\n",
            serde_json::to_string(&cwd).unwrap()
        ),
    )
    .unwrap();

    let router = app_with_two_models(&root, &project, &agent_dir);
    let zh = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"set_ui_locale","locale":"zh-CN"}"#),
        &[],
    )
    .await;
    assert_eq!(zh.status, StatusCode::OK, "{}", zh.text());
    let prompt = zh.json()["data"]["systemPrompt"]
        .as_str()
        .expect("set_ui_locale 必须返回 systemPrompt")
        .to_string();

    // 每类标签都必须以「整行就是 <tag>」的形式出现，且成对。
    let lines: Vec<&str> = prompt.lines().collect();
    for tag in ["role", "tools", "rules", "project_context", "cwd"] {
        let open = format!("<{tag}>");
        let close = format!("</{tag}>");
        let open_at = lines
            .iter()
            .position(|line| *line == open)
            .unwrap_or_else(|| panic!("`{open}` 必须独占一行：{prompt}"));
        let close_at = lines
            .iter()
            .position(|line| *line == close)
            .unwrap_or_else(|| panic!("`{close}` 必须独占一行：{prompt}"));
        assert!(open_at < close_at, "`{tag}` 段的标签顺序反了：{prompt}");
    }

    // 节之间必须空行分隔，否则两个块会被切成同一个正文。
    assert!(
        prompt.contains("</tools>\n\n<rules>"),
        "节之间要空行分隔：{prompt}"
    );

    match previous {
        Some(value) => std::env::set_var("TOILER_AGENT_DIR", value),
        None => std::env::remove_var("TOILER_AGENT_DIR"),
    }
    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
    std::fs::remove_dir_all(&project).ok();
}

/// 普通对话模式（输入框左侧 π 图标）：**不带系统提示词**，也不带任何工具。
///
/// 这条用例守着一次真实踩过的坑：`set_chat_mode` 曾经在 Rust 侧不存在，
/// 前端删腾后只收到「不支持的 agent 命令」，而它只把错存进 `console.error`。
/// 于是界面上图标变强调色、占位符变「随便聊聊…」，但实际上提示词与工具
/// 全是工作模式的 —— 模型照样去 `read` 项目的 `AGENTS.md`。
///
/// 前端对应位置：`hooks/useAgentSession.ts` 的模式同步 effect 发
/// `{"type":"set_chat_mode",“on”:…}`，`components/ChatInput.tsx` 的
/// `.chat-composer-mark-button` 是开关本体。
#[tokio::test]
// 串行锁跨 await 持有是故意的（同其余改 `TOILER_AGENT_DIR` 的用例）。
#[allow(clippy::await_holding_lock)]
async fn chat_mode_sends_no_system_prompt_and_no_tools() {
    let _env = env_guard();
    let root = fixture_root("chatmode");
    let agent_dir = fixture_root("chatmode-agent");
    let project = fixture_root("chatmode-project");
    std::fs::write(
        project.join("AGENTS.md"),
        "# 项目约定\n\n改代码前先跑 cargo test。\n",
    )
    .unwrap();

    let previous = std::env::var("TOILER_AGENT_DIR").ok();
    std::env::set_var("TOILER_AGENT_DIR", &agent_dir);

    let cwd = project.to_string_lossy().to_string();
    let dir = root.join(toiler_session::session_directory_name(&cwd));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join(toiler_session::session_file_name(1794292904431, "sess-a")),
        format!(
            "{{\"type\":\"session\",\"version\":3,\"id\":\"sess-a\",\"timestamp\":\"2026-11-10T06:41:44.431Z\",\"cwd\":{}}}\n",
            serde_json::to_string(&cwd).unwrap()
        ),
    )
    .unwrap();

    let router = app_with_two_models(&root, &project, &agent_dir);

    // 先拿一份工作模式的提示词作对照，确认 AGENTS.md 本来就在上下文里。
    let work = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"set_ui_locale","locale":"zh-CN"}"#),
        &[],
    )
    .await;
    assert_eq!(work.status, StatusCode::OK, "{}", work.text());
    let work_prompt = work.json()["data"]["systemPrompt"]
        .as_str()
        .unwrap()
        .to_string();
    assert!(work_prompt.contains("<project_context>"), "{work_prompt}");

    // 切到普通对话模式
    let chat = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"set_chat_mode","on":true}"#),
        &[],
    )
    .await;
    assert_eq!(chat.status, StatusCode::OK, "{}", chat.text());
    let chat_json = chat.json();
    assert_eq!(chat_json["data"]["chatMode"], Value::Bool(true));
    assert_eq!(
        chat_json["data"]["systemPrompt"],
        Value::String(String::new()),
        "普通对话模式必须不带系统提示词（含语言指令）：{}",
        chat.text()
    );
    assert_eq!(
        chat_json["data"]["toolNames"],
        Value::Array(Vec::new()),
        "普通对话模式不能启任何工具：{}",
        chat.text()
    );

    // `get_state` 必须是同一份：面板不能显示一份、实际又发另一份
    let state = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"get_state"}"#),
        &[],
    )
    .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.text());
    let state_json = state.json();
    let reported = state_json["data"]["systemPrompt"].as_str().unwrap();
    assert_eq!(reported, "", "get_state 也要报空提示词");
    assert!(!reported.contains("project_instructions"), "{reported}");
    assert!(!reported.contains("AGENTS.md"), "{reported}");
    assert_eq!(state_json["data"]["chatMode"], Value::Bool(true));

    // 工具也是空的：`system_time` 这类桌面工具平时不受预设控制，
    // 普通对话模式属于「不使用任何工具」，所以它们也得停。
    let tools = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"get_tools"}"#),
        &[],
    )
    .await;
    assert_eq!(tools.status, StatusCode::OK, "{}", tools.text());
    for tool in tools.json()["data"].as_array().unwrap() {
        assert_eq!(
            tool["active"],
            Value::Bool(false),
            "普通对话模式下不能有激活的工具：{}",
            tools.text()
        );
    }

    // 切回工作模式：带上前端记着的预设，提示词与工具都要回来。
    let back = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"set_chat_mode","on":false,"toolNames":["read","bash","edit","write"]}"#),
        &[],
    )
    .await;
    assert_eq!(back.status, StatusCode::OK, "{}", back.text());
    let back_json = back.json();
    assert_eq!(back_json["data"]["chatMode"], Value::Bool(false));
    let back_prompt = back_json["data"]["systemPrompt"].as_str().unwrap();
    assert!(
        back_prompt.starts_with("<role>\n")
            && back_prompt.contains("始终使用简体中文回复，除非用户明确要求其他语言。\n</role>"),
        "切回去要恢复工作模式的角色和回复语言：{back_prompt}"
    );
    // AGENTS.md 重新回到 `<project_context>`（有 read 时压成路径）
    assert!(
        back_prompt.contains(&format!("- {cwd}/AGENTS.md")),
        "{back_prompt}"
    );
    let back_tools: Vec<&str> = back_json["data"]["toolNames"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    assert!(back_tools.contains(&"read"), "{back_tools:?}");
    assert!(back_tools.contains(&"bash"), "{back_tools:?}");

    match previous {
        Some(value) => std::env::set_var("TOILER_AGENT_DIR", value),
        None => std::env::remove_var("TOILER_AGENT_DIR"),
    }
    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
    std::fs::remove_dir_all(&project).ok();
}

/// `task_progress` 的任务列表要能从 transcript 恢复，并且必须出现在
/// `get_state` 的两个扩展字段里 —— 前端任务框读的就是它们
/// （`useAgentSession.ts` 的 `setExtensionStatuses` / `setExtensionWidgets`）。
///
/// pi 在 `session_start` 时从分支里的 `toolResult.details` 重建任务列表，
/// 这里往会话文件里放一条真实的 `task_progress` 结果，验证同一条恢复路径。
// 串行锁跨 await 持有是故意的（同其余改 `TOILER_AGENT_DIR` 的用例）。
#[allow(clippy::await_holding_lock)]
#[tokio::test]
async fn task_progress_restores_from_transcript_into_get_state() {
    let _env = env_guard();
    let root = fixture_root("taskprogress");
    let agent_dir = fixture_root("taskprogress-agent");
    let previous = std::env::var("TOILER_AGENT_DIR").ok();
    std::env::set_var("TOILER_AGENT_DIR", &agent_dir);

    let entry = r#"{"type":"message","id":"tp1","parentId":null,"timestamp":"2026-11-10T06:41:46.000Z","message":{"role":"toolResult","toolCallId":"call_1","toolName":"task_progress","content":[{"type":"text","text":"已完成 0/2"}],"details":{"tasks":[{"id":"a","title":"写代码","status":"in_progress"},{"id":"b","title":"跑测试","status":"pending"}]},"isError":false,"timestamp":1794292906000}}"#;
    write_session(&root, &[entry]);
    let router = app_with_two_models(&root, Path::new("/tmp/demo"), &agent_dir);

    let state = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"get_state"}"#),
        &[],
    )
    .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.text());
    let data = state.json()["data"].clone();

    let statuses = data["extensionStatuses"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(statuses.len(), 1, "{data}");
    assert_eq!(statuses[0]["key"], "task-progress");
    let text = statuses[0]["text"].as_str().unwrap();
    assert!(text.starts_with("任务 0/2"), "{text}");
    assert!(text.contains("正在执行：写代码"), "{text}");

    let widgets = data["extensionWidgets"]
        .as_array()
        .cloned()
        .unwrap_or_default();
    assert_eq!(widgets.len(), 1, "{data}");
    assert_eq!(widgets[0]["key"], "任务进度");
    assert_eq!(widgets[0]["placement"], "aboveEditor");
    let lines: Vec<&str> = widgets[0]["lines"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|line| line.as_str())
        .collect();
    assert_eq!(lines, vec!["已完成 0/2", "● 写代码", "○ 跑测试"]);

    // 没有提问时不该有悬挂的 UI 请求
    assert!(
        data["pendingUiRequests"].as_array().unwrap().is_empty(),
        "{data}"
    );

    match previous {
        Some(value) => std::env::set_var("TOILER_AGENT_DIR", value),
        None => std::env::remove_var("TOILER_AGENT_DIR"),
    }
    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
}

/// 读一个 settings.json 文件（测试用；文件必须是合法 JSON 对象）。
fn read_settings_file(path: &Path) -> Value {
    let text =
        std::fs::read_to_string(path).unwrap_or_else(|error| panic!("读 {path:?} 失败：{error}"));
    serde_json::from_str(&text).unwrap_or_else(|error| panic!("解析 {path:?} 失败：{error}"))
}

/// 排队消息的三个消费方必须各自拿到对得上的形状。
///
/// 阶段 6 走查「排队没生效」时发现的是一串同源缺陷：
/// 1. `get_state.queuedMessages` 发的是**数量**（`usize`），而桌面端排队条
///    （`ChatInput` 的 `queuedMessages?.steering.length`）与撤回按钮都按
///    **文本数组**消费 —— `.length` 恒 `undefined`，排队条永远空白；
/// 2. `clear_queue` 没实现，前端撤回按钮拿到 500，只弹一句
///    「Failed to recall queued messages」；
/// 3. `prompt.streamingBehavior` 没进 `deliver_as`，运行中发的 follow-up
///    被当成 steer 立刻注入。
///
/// 这里守着 1 与 2 的形状：`queuedMessages` 是数组（空时也是 `[]`），
/// `clear_queue` 返回被清掉的文本而不是报错。手机端 `/api/mobile/state`
/// 的 `queue` 仍然是数量（`http_contract.rs` 的用例守着）。
#[tokio::test]
// 串行锁跨 await 持有是故意的，理由同 `new_session_honours_tool_names_and_bash_rule`。
#[allow(clippy::await_holding_lock)]
async fn queued_messages_are_text_arrays_and_clear_queue_round_trips() {
    let _env = env_guard();
    let root = fixture_root("queue-shape");
    let agent_dir = fixture_root("queue-shape-agent");
    let project = fixture_root("queue-shape-project");
    let previous = std::env::var("TOILER_AGENT_DIR").ok();
    std::env::set_var("TOILER_AGENT_DIR", &agent_dir);
    let router = app_with_two_models(&root, &project, &agent_dir);

    let body = json!({ "cwd": project.to_string_lossy(), "type": "ensure_session" }).to_string();
    let created = call(
        router.clone(),
        "POST",
        "/api/agent/new",
        Some(body.as_str()),
        &[],
    )
    .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    let sid = created.json()["sessionId"].as_str().unwrap().to_string();

    // 1) `get_state.queuedMessages`：两条队列都得是数组，不能是数字。
    let state = call(
        router.clone(),
        "POST",
        &format!("/api/agent/{sid}"),
        Some(r#"{"type":"get_state"}"#),
        &[],
    )
    .await;
    assert_eq!(state.status, StatusCode::OK, "{}", state.text());
    let data = state.json()["data"].clone();
    for key in ["steering", "followUp"] {
        assert!(
            data["queuedMessages"][key].is_array(),
            "queuedMessages.{key} 必须是文本数组（前端读 .length）：{data}"
        );
        assert!(
            data["queuedMessages"][key].as_array().unwrap().is_empty(),
            "新会话没有排队消息：{data}"
        );
    }

    // 2) `clear_queue`：空队列也返回 `{steering:[], followUp:[]}`，
    //    以前这条命令不存在，前端撤回直接 500。
    let cleared = call(
        router.clone(),
        "POST",
        &format!("/api/agent/{sid}"),
        Some(r#"{"type":"clear_queue"}"#),
        &[],
    )
    .await;
    assert_eq!(cleared.status, StatusCode::OK, "{}", cleared.text());
    let cleared = cleared.json()["data"].clone();
    assert_eq!(cleared["steering"], json!([]), "{cleared}");
    assert_eq!(cleared["followUp"], json!([]), "{cleared}");

    // 3) `/api/mobile/state.queue` 仍是数量：与桌面端形状不同是故意的。
    let mobile = call(
        router.clone(),
        "GET",
        &format!("/api/mobile/state?session={sid}"),
        None,
        &[],
    )
    .await;
    assert_eq!(mobile.status, StatusCode::OK, "{}", mobile.text());
    let mobile = mobile.json();
    assert_eq!(mobile["queue"]["steering"], 0, "{mobile}");
    assert_eq!(mobile["queue"]["followUp"], 0, "{mobile}");

    match previous {
        Some(value) => std::env::set_var("TOILER_AGENT_DIR", value),
        None => std::env::remove_var("TOILER_AGENT_DIR"),
    }
    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
    std::fs::remove_dir_all(&project).ok();
}

/// `ChatInput` 按 `queue_update` 刷新排队条：后续消息开始处理时就应消失，
/// 不能把仍在排队的消息一起清掉，也不能在 `prompt_done` 之前切回普通发送。
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn follow_up_leaves_visible_queue_before_its_reply_finishes() {
    use std::sync::Arc;
    use std::time::Duration;

    use rpi_ai::{
        AssistantMessage, AssistantMessageEvent, AssistantMessageEventStream, Content, Context,
        DoneReason, Model, Provider, SimpleStreamOptions, StopReason,
    };
    use tokio::sync::Semaphore;

    struct PausedProvider {
        model: Model,
        replies: Arc<Semaphore>,
    }

    #[async_trait::async_trait]
    impl Provider for PausedProvider {
        fn id(&self) -> &str {
            self.model.provider.as_str()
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
            let (mut producer, stream) =
                rpi_ai::event_stream::create_assistant_message_event_stream_with_cancellation(
                    &options.signal,
                );
            let replies = self.replies.clone();
            let mut message = AssistantMessage::terminal(
                model.api.clone(),
                model.provider.clone(),
                model.id.clone(),
                StopReason::Stop,
                "",
                0,
            );
            message.error_message = None;
            message.content = vec![Content::text("收到")];
            tokio::spawn(async move {
                replies.acquire().await.unwrap().forget();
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

    async fn wait_event(body: &mut Body, label: &str, matches: impl Fn(&Value) -> bool) -> Value {
        tokio::time::timeout(Duration::from_secs(5), async {
            loop {
                let frame = body.frame().await.unwrap().unwrap();
                let bytes = frame.into_data().unwrap();
                let Some(data) = std::str::from_utf8(&bytes).unwrap().strip_prefix("data: ") else {
                    continue;
                };
                let event: Value = serde_json::from_str(data).unwrap();
                assert_ne!(event["type"], "run_error", "{event}");
                if matches(&event) {
                    return event;
                }
                assert_ne!(event["type"], "prompt_done", "在等{label}时提前收到终态");
            }
        })
        .await
        .unwrap_or_else(|_| panic!("没有收到{label}"))
    }

    let dir = fixture_root("queue-delivery");
    let mut catalog = ModelCatalog::from_config(
        json!({ "providers": { "stub": {
            "api": "openai-completions",
            "baseUrl": "https://example.test/v1",
            "apiKey": "test-key",
            "models": [{"id": "stub"}]
        }}}),
        None,
    )
    .unwrap();
    let replies = Arc::new(Semaphore::new(0));
    catalog.providers = vec![Arc::new(PausedProvider {
        model: catalog.model_for("stub", "stub").unwrap().clone(),
        replies: replies.clone(),
    })];
    let state = AppState::with_cwd(dir.join("sessions"), catalog, &dir)
        .with_binding("127.0.0.1", 30141)
        .with_stores(
            toiler_server::auth::AuthStore::new(dir.join("auth.json")),
            toiler_server::models_json::ModelsFile::at(dir.join("models.json")),
            toiler_server::settings::SettingsFile::at(dir.join("settings.json")),
            toiler_server::projects::ProjectStore::at(dir.join("work.sqlite")),
            toiler_server::trust::TrustStore::at(dir.join("trust.json")),
        );
    let router = routes::router(state.clone());
    let request = json!({"cwd": dir, "type": "ensure_session"}).to_string();
    let created = call(
        router.clone(),
        "POST",
        "/api/agent/new",
        Some(&request),
        &[],
    )
    .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    let created = created.json();
    let sid = created["sessionId"].as_str().unwrap();
    let url = format!("/api/agent/{sid}");
    let response = router
        .clone()
        .oneshot(
            Request::builder()
                .uri(format!("{url}/events"))
                .header("host", "127.0.0.1:30141")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let mut events = response.into_body();
    wait_event(&mut events, "连接帧", |event| {
        event["type"] == "connected"
    })
    .await;

    for (message, expected_queue) in [
        ("第一条", None),
        ("第二条", Some(json!(["第二条"]))),
        ("第三条", Some(json!(["第二条", "第三条"]))),
    ] {
        let prompt = json!({"type": "prompt", "message": message, "streamingBehavior": "followUp"});
        let sent = call(router.clone(), "POST", &url, Some(&prompt.to_string()), &[]).await;
        assert_eq!(sent.status, StatusCode::OK, "{}", sent.text());
        if let Some(expected) = expected_queue {
            let update = wait_event(&mut events, "入队帧", |event| {
                event["type"] == "queue_update"
            })
            .await;
            assert_eq!(update["followUp"], expected);
        } else {
            wait_event(&mut events, "首轮开始帧", |event| {
                event["type"] == "agent_start"
            })
            .await;
        }
    }

    for (delivered, expected_queue) in [("第二条", json!(["第三条"])), ("第三条", json!([]))]
    {
        replies.add_permits(1);
        wait_event(&mut events, "排队消息投递帧", |event| {
            event["type"] == "message_end"
                && event["message"]["role"] == "user"
                && event["message"]["content"] == delivered
        })
        .await;
        // 故意扣住这次回复，旧实现只在整轮结束时通知，永远等不到这帧。
        let update = wait_event(&mut events, "出队帧", |event| {
            event["type"] == "queue_update"
        })
        .await;
        assert_eq!(update["followUp"], expected_queue);
        assert_eq!(update["steering"], json!([]));
    }

    replies.add_permits(1);
    wait_event(&mut events, "agent_end", |event| {
        event["type"] == "agent_end"
    })
    .await;
    let done = wait_event(&mut events, "整轮终态帧", |event| {
        event["type"] == "prompt_done"
    })
    .await;
    assert_eq!(done, json!({"type": "prompt_done", "agentSettled": true}));
    let idle = call(router.clone(), "GET", &url, None, &[]).await;
    assert_eq!(idle.json(), json!({"running": false}));

    // 恢复普通发送后能继续新一轮，不会收到上一轮残留的终态帧。
    let prompt = json!({"type": "prompt", "message": "下一轮"}).to_string();
    let sent = call(router.clone(), "POST", &url, Some(&prompt), &[]).await;
    assert_eq!(sent.status, StatusCode::OK, "{}", sent.text());
    wait_event(&mut events, "下一轮开始帧", |event| {
        event["type"] == "agent_start"
    })
    .await;
    replies.add_permits(1);
    wait_event(&mut events, "下一轮终态帧", |event| event == &done).await;
    drop(events);
    state.live().remove(sid).await;
    std::fs::remove_dir_all(dir).unwrap();
}

/// 「从此处编辑」：被编辑的那条消息**连同它之后的内容**一起从分支上消失，
/// 之后重发的新消息挂在父节点下（旧消息留在旧分支）。
///
/// 前端 `MessageView` 的编辑按钮发 `navigate_tree` 时带 `hideTarget: true`。
/// 以前它和其他两个导航入口一样只把叶子移到条目**自己**上，于是列表里那条
/// 消息原样留着 —— 用户看到的是「点了编辑，但对话没变」。
#[tokio::test]
// 依赖进程级 TOILER_AGENT_DIR，理由同其他串行用例。
#[allow(clippy::await_holding_lock)]
async fn edit_from_here_hides_target_and_everything_after_it() {
    let _env = env_guard();
    let root = fixture_root("edithere");
    let agent_dir = fixture_root("edithere-agent");
    let previous = std::env::var("TOILER_AGENT_DIR").ok();
    std::env::set_var("TOILER_AGENT_DIR", &agent_dir);
    write_session(
        &root,
        &[
            r#"{"type":"message","id":"m1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"第一个问题"}],"timestamp":1794292905000}}"#,
            r#"{"type":"message","id":"m2","parentId":"m1","timestamp":"2026-11-10T06:41:46.000Z","message":{"role":"assistant","content":[{"type":"text","text":"第一个回答"}],"api":"openai-completions","provider":"first","model":"model-a","usage":{"input":1,"output":1,"cacheRead":0,"cacheWrite":0,"totalTokens":2,"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}},"stopReason":"stop","timestamp":1794292906000}}"#,
            r#"{"type":"message","id":"m3","parentId":"m2","timestamp":"2026-11-10T06:41:47.000Z","message":{"role":"user","content":[{"type":"text","text":"要改的问题"}],"timestamp":1794292907000}}"#,
            r#"{"type":"message","id":"m4","parentId":"m3","timestamp":"2026-11-10T06:41:48.000Z","message":{"role":"assistant","content":[{"type":"text","text":"要丢弃的回答"}],"api":"openai-completions","provider":"first","model":"model-a","usage":{"input":1,"output":1,"cacheRead":0,"cacheWrite":0,"totalTokens":2,"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}},"stopReason":"stop","timestamp":1794292908000}}"#,
        ],
    );
    let router = app_with_two_models(&root, Path::new("/tmp/demo"), &agent_dir);

    // 1) 编辑 m3：叶子退到 m2，m3 与 m4 都不在分支上。
    let edited = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"navigate_tree","targetId":"m3","hideTarget":true}"#),
        &[],
    )
    .await;
    assert_eq!(edited.status, StatusCode::OK, "{}", edited.text());
    let edited = edited.json()["data"].clone();
    assert_eq!(edited["cancelled"], false, "{edited}");
    assert_eq!(edited["leafId"], "m2", "叶子应退到父节点：{edited}");

    let hidden = call(
        router.clone(),
        "GET",
        "/api/sessions/sess-a/context?leafId=m2",
        None,
        &[],
    )
    .await;
    let hidden = hidden.json();
    let texts: Vec<&str> = hidden["context"]["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["content"][0]["text"].as_str().unwrap())
        .collect();
    assert_eq!(texts, vec!["第一个问题", "第一个回答"], "{hidden}");

    // 2) 对照：不带 `hideTarget` 的导航（消息树点节点）仍把叶子放在条目自己上。
    let navigated = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"navigate_tree","targetId":"m3"}"#),
        &[],
    )
    .await;
    let navigated = navigated.json()["data"].clone();
    assert_eq!(navigated["leafId"], "m3", "{navigated}");

    // 3) 编辑第一条消息：父节点是 null，叶子移到「无」。
    let root_edit = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"navigate_tree","targetId":"m1","hideTarget":true}"#),
        &[],
    )
    .await;
    assert_eq!(root_edit.status, StatusCode::OK, "{}", root_edit.text());
    assert_eq!(
        root_edit.json()["data"]["leafId"],
        Value::Null,
        "{}",
        root_edit.text()
    );

    match previous {
        Some(value) => std::env::set_var("TOILER_AGENT_DIR", value),
        None => std::env::remove_var("TOILER_AGENT_DIR"),
    }
    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
}

/// 重启后续聊：输入框读到的历史模型也必须用于初始化实际会话，不能被全局偏好覆盖。
#[tokio::test]
async fn resumed_session_uses_the_model_shown_in_the_composer() {
    let root = fixture_root("resume-model");
    let agent_dir = fixture_root("resume-model-agent");
    std::fs::write(
        agent_dir.join("settings.json"),
        r#"{"defaultProvider":"first","defaultModel":"model-a"}"#,
    )
    .unwrap();
    let router = app_with_two_models(&root, Path::new("/tmp/demo"), &agent_dir);
    let path = write_session(
        &root,
        &[
            r#"{"type":"model_change","id":"m1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","provider":"second","modelId":"model-b"}"#,
            r#"{"type":"message","id":"a1","parentId":"m1","timestamp":"2026-11-10T06:41:46.000Z","message":{"role":"assistant","content":[{"type":"text","text":"在"}],"api":"openai-completions","provider":"first","model":"model-a","stopReason":"stop","timestamp":1794292906000}}"#,
        ],
    );
    let before = std::fs::read(&path).unwrap();
    let session = get(router.clone(), "/api/sessions/sess-a").await.json();
    let state = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"get_state"}"#),
        &[],
    )
    .await
    .json();
    assert_eq!(
        session["context"]["model"],
        json!({"provider":"second","modelId":"model-b"})
    );
    assert_eq!(
        state["data"]["model"]["provider"],
        session["context"]["model"]["provider"]
    );
    assert_eq!(
        state["data"]["model"]["id"],
        session["context"]["model"]["modelId"]
    );
    assert_eq!(std::fs::read(&path).unwrap(), before);
    assert_eq!(
        get(router, "/api/models").await.json()["defaultModel"],
        json!({"provider":"first","modelId":"model-a"})
    );
    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
}

/// 会话文件里**没有** `model_change` 条目时，`context.model` 仍要回显模型。
///
/// pi 早期会话（以及个别新建路径）只把模型记在每条 assistant 消息的
/// `provider`/`model` 上，不写 `model_change`。只认 `model_change` 的话
/// `context.model` 恒为 null，前端 `ChatInput` 的模型按钮就退化成文案
/// 「选择模型」—— 用户报的就是「模型名偶尔丢失」。用户本机 113 个会话里
/// 有 4 个是这种形状（实测）。
#[tokio::test]
async fn context_model_falls_back_to_assistant_message() {
    let root = fixture_root("model-fallback");
    let agent_dir = fixture_root("model-fallback-agent");
    write_session(
        &root,
        &[
            r#"{"type":"message","id":"u1","parentId":null,"timestamp":"2026-11-10T06:41:45.000Z","message":{"role":"user","content":[{"type":"text","text":"你好"}],"timestamp":1794292905000}}"#,
            r#"{"type":"message","id":"a1","parentId":"u1","timestamp":"2026-11-10T06:41:46.000Z","message":{"role":"assistant","content":[{"type":"text","text":"在"}],"api":"openai-completions","provider":"local","model":"deepseek-flash","usage":{"input":1,"output":1,"cacheRead":0,"cacheWrite":0,"totalTokens":2,"cost":{"input":0,"output":0,"cacheRead":0,"cacheWrite":0,"total":0}},"stopReason":"stop","timestamp":1794292906000}}"#,
        ],
    );
    let router = app_with_two_models(&root, Path::new("/tmp/demo"), &agent_dir);

    let session = get(router, "/api/sessions/sess-a?leafId=a1").await.json();
    assert_eq!(
        session["context"]["model"]["provider"], "local",
        "没有 model_change 时要用 assistant 消息兜底：{session}"
    );
    assert_eq!(
        session["context"]["model"]["modelId"], "deepseek-flash",
        "{session}"
    );
}

/// 旧模型已不在目录时，输入框显示下一轮实际会用的模型，但旧回复的标签不变。
#[tokio::test]
async fn unavailable_history_model_falls_back_consistently() {
    let root = fixture_root("model-unavailable");
    let agent_dir = fixture_root("model-unavailable-agent");
    write_session(
        &root,
        &[
            r#"{"type":"message","id":"a1","parentId":null,"timestamp":"2026-11-10T06:41:46.000Z","message":{"role":"assistant","content":[{"type":"text","text":"在"}],"api":"openai-completions","provider":"removed","model":"removed-model","stopReason":"stop","timestamp":1794292906000}}"#,
        ],
    );
    let router = app_with_two_models(&root, Path::new("/tmp/demo"), &agent_dir);
    let session = get(router.clone(), "/api/sessions/sess-a").await.json();
    assert_eq!(
        session["context"]["model"],
        json!({"provider":"first","modelId":"model-a"})
    );
    assert_eq!(session["context"]["messages"][0]["model"], "removed-model");
    let state = call(
        router,
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"get_state"}"#),
        &[],
    )
    .await
    .json();
    assert_eq!(state["data"]["model"]["id"], "model-a");
    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
}

/// `/api/models` 的 `defaultModel` 必须真的出现在 `modelList` 里。
///
/// 前端 `useAgentSession.ts:loadModels()` 拿 `defaultModel` 去 `modelList` 里
/// `find`，找不到就**静默**退回 `modelList[0]`：
///
/// ```ts
/// const displayModel = match ?? nextModelList[0];
/// ```
///
/// 而 `/api/agent/new` 建会话用的是 `AppState::default_model_ref()`（`settings.json`
/// 优先）。两边以前是两套解析：`/api/models` 取 `catalog.default_entry()`
/// （`models.json` 里第一个可用项），它被 `enabledModels` 挡在可见范围外时，
/// 界面就显示成列表里排第一的模型，实际对话却用设置里那个 —— 用户看到选择器
/// 写着 `GPT 5.6 Sol`、回复却来自 `DeepSeek`，且切换前后都不给任何提示。
///
/// 这里用一份真实形状的配置把那个场景钉死：`models.json` 的排第一项是
/// `OpenAI/gpt-5.4`，`enabledModels` 只放行 `OpenAI/gpt-5.6-sol` 等，
/// `settings.json` 的默认模型指向 `apisets/deepseek-v4.1-flash`。
#[tokio::test]
async fn default_model_is_inside_the_visible_model_list() {
    let root = fixture_root("default-model-visible");
    let agent_dir = fixture_root("default-model-visible-agent");
    std::fs::create_dir_all(&agent_dir).unwrap();
    std::fs::write(
        agent_dir.join("models.json"),
        r#"{"providers":{
            "OpenAI":{
                "api":"openai-responses",
                "baseUrl":"https://openai.example.test/v1",
                "apiKey":"k",
                "models":[
                    {"id":"gpt-5.4","name":"GPT 5.4"},
                    {"id":"gpt-5.6-sol","name":"GPT 5.6 Sol","reasoning":true}
                ]
            },
            "apisets":{
                "api":"openai-completions",
                "baseUrl":"https://apisets.example.test/v1",
                "apiKey":"k",
                "models":[{"id":"deepseek-v4.1-flash","name":"DeepSeek Flash"}]
            }
        }}"#,
    )
    .unwrap();
    // `gpt-5.4` 是 `models.json` 里的第一项（= catalog 默认），但**不在**可见范围内。
    std::fs::write(
        agent_dir.join("settings.json"),
        r#"{"defaultProvider":"apisets","defaultModel":"deepseek-v4.1-flash",
            "enabledModels":["OpenAI/gpt-5.6-sol","apisets/deepseek-v4.1-flash"]}"#,
    )
    .unwrap();

    let router = app_with_models_from_agent_dir(&root, &root, &agent_dir);
    let body = get(router.clone(), "/api/models").await.json();

    let list = body["modelList"].as_array().expect("modelList 必须是数组");
    let ids: Vec<(&str, &str)> = list
        .iter()
        .map(|m| (m["provider"].as_str().unwrap(), m["id"].as_str().unwrap()))
        .collect();
    assert_eq!(
        ids,
        vec![
            ("OpenAI", "gpt-5.6-sol"),
            ("apisets", "deepseek-v4.1-flash")
        ],
        "enabledModels 决定可见范围，gpt-5.4 不该出现：{body}"
    );

    let default_model = &body["defaultModel"];
    let (provider, model_id) = (
        default_model["provider"]
            .as_str()
            .expect("默认模型不该是 null"),
        default_model["modelId"].as_str().unwrap(),
    );
    assert!(
        ids.contains(&(provider, model_id)),
        "defaultModel {provider}/{model_id} 不在 modelList 里，前端会静默退回 \
         modelList[0]（界面显示与实际使用的模型分家）：{body}"
    );
    // 设置里选的那一项优先，而不是 catalog 的 gpt-5.4 也不是 modelList[0]。
    assert_eq!(
        (provider, model_id),
        ("apisets", "deepseek-v4.1-flash"),
        "settings.json 的默认模型必须优先：{body}"
    );

    // 建会话拿到的模型必须与 `/api/models` 的 `defaultModel` 一致 —— 这正是
    // 用户报的「选择器写着 A、实际对话走 B」那条断链。
    let request = json!({ "cwd": root.to_string_lossy(), "type": "ensure_session" }).to_string();
    let created = call(
        router,
        "POST",
        "/api/agent/new",
        Some(request.as_str()),
        &[],
    )
    .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    let created = created.json();
    assert_eq!(
        (
            created["model"]["provider"].as_str(),
            created["model"]["modelId"].as_str()
        ),
        (Some(provider), Some(model_id)),
        "建会话用的模型必须就是模型选择器显示的那一个：{created}"
    );

    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
}

/// 可见范围里没有 catalog 默认项时，`defaultModel` 退到可见范围的第一个。
///
/// 与上一条同源：只要 `defaultModel` 落在 `modelList` 外，前端的 `?? nextModelList[0]`
/// 就会把它悄悄换掉。这里把 `models.json` 的第一项整个排除掉，验证退路也走可见范围。
#[tokio::test]
async fn default_model_falls_back_within_the_visible_scope() {
    let root = fixture_root("default-model-scope");
    let agent_dir = fixture_root("default-model-scope-agent");
    std::fs::create_dir_all(&agent_dir).unwrap();
    std::fs::write(
        agent_dir.join("models.json"),
        r#"{"providers":{
            "hidden":{"api":"openai-completions","baseUrl":"https://a.example.test/v1","apiKey":"k","models":[{"id":"secret"}]},
            "shown":{"api":"openai-completions","baseUrl":"https://b.example.test/v1","apiKey":"k","models":[{"id":"m1"},{"id":"m2"}]}
        }}"#,
    )
    .unwrap();
    // 设置里的默认模型指向被 `enabledModels` 排除的 provider。
    std::fs::write(
        agent_dir.join("settings.json"),
        r#"{"defaultProvider":"hidden","defaultModel":"secret","enabledModels":["shown/*"]}"#,
    )
    .unwrap();

    let body = get(
        app_with_models_from_agent_dir(&root, &root, &agent_dir),
        "/api/models",
    )
    .await
    .json();
    let list = body["modelList"].as_array().unwrap();
    assert_eq!(list.len(), 2, "只有 shown/* 可见：{body}");
    let default_model = &body["defaultModel"];
    assert_eq!(
        default_model["provider"], "shown",
        "设置里的默认模型不可见时必须退到可见范围内：{body}"
    );
    assert_eq!(default_model["modelId"], "m1", "{body}");

    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
}

/// 新会话里选的模型必须真的被采用，不能被默认模型顶掉。
///
/// 前端 `useAgentSession.ts:ensureNewSession()` 在草稿页选过模型时会把那一对
/// 放进 body：
///
/// ```ts
/// ...(selectedModel ? { provider: selectedModel.provider, modelId: selectedModel.modelId } : {})
/// ```
///
/// 而 `POST /api/agent/new` 早先**完全不看这两个字段**，一律用
/// `AppState::default_model_ref()` 建会话。于是「新会话里不管选什么都会被重置」
/// 就这么发生了：响应里的 `model` 是默认模型，前端 `ensureNewSession()` 又直接拿
/// 它当新会话默认值（`if (!selectedModel) setNewSessionDefaultModel(result.model)`），
/// 界面当场跳回默认模型，看起来像选择被静默回滚。
///
/// 这里钉两条：选中的模型要进响应，且第一个 prompt 真的发给它。
#[tokio::test]
async fn new_session_honours_the_requested_model() {
    let root = fixture_root("newmodel");
    let agent_dir = fixture_root("newmodel-agent");
    let project = fixture_root("newmodel-project");
    let router = app_with_two_models(&root, &project, &agent_dir);

    // 这个 Router 的 catalog 里 first/model-a 是第一个可用项（= 默认模型），
    // 所以选 second/model-b 能区分「用了选择」与「用了默认」。
    let body = json!({
        "cwd": project.to_string_lossy(),
        "type": "ensure_session",
        "provider": "second",
        "modelId": "model-b",
    })
    .to_string();
    let created = call(
        router.clone(),
        "POST",
        "/api/agent/new",
        Some(body.as_str()),
        &[],
    )
    .await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    let created = created.json();
    assert_eq!(
        (
            created["model"]["provider"].as_str(),
            created["model"]["modelId"].as_str()
        ),
        (Some("second"), Some("model-b")),
        "响应里的 model 必须是用户选的那个，否则前端会把默认模型写回界面：{created}"
    );

    // `get_state` 也要是选中的模型（前端切换后会读它校正界面）。
    let sid = created["sessionId"].as_str().unwrap().to_string();
    let state = call(
        router.clone(),
        "POST",
        &format!("/api/agent/{sid}"),
        Some(r#"{"type":"get_state"}"#),
        &[],
    )
    .await
    .json();
    assert_eq!(
        state["data"]["model"]["provider"], "second",
        "get_state 也必须是选中的模型：{state}"
    );
    assert_eq!(state["data"]["model"]["id"], "model-b", "{state}");

    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
    std::fs::remove_dir_all(&project).ok();
}

/// `ModelPicker` 最近选择应影响 `/api/models` 和后续 `/api/agent/new`，
/// 即使服务重启也保留；打开旧会话和选择无效模型不应覆盖偏好。
#[tokio::test]
async fn new_sessions_remember_the_last_selected_model() {
    let root = fixture_root("recentmodel");
    let agent_dir = fixture_root("recentmodel-agent");
    let project = fixture_root("recentmodel-project");
    write_session(&root, &[]);
    let settings_path = agent_dir.join("settings.json");
    std::fs::write(
        &settings_path,
        r#"{"defaultProvider":"first","defaultModel":"model-a","customSetting":true}"#,
    )
    .unwrap();
    let router = app_with_two_models(&root, &project, &agent_dir);
    let switched = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"set_model","provider":"second","modelId":"model-b"}"#),
        &[],
    )
    .await;
    assert_eq!(switched.status, StatusCode::OK, "{}", switched.text());
    let models = get(router, "/api/models").await.json();
    assert_eq!(
        models["defaultModel"],
        json!({"provider":"second","modelId":"model-b"})
    );

    // 重新构建状态模拟重启，证明不是仅保存在活会话中。
    let router = app_with_two_models(&root, &project, &agent_dir);
    let invalid = call(
        router.clone(),
        "POST",
        "/api/agent/sess-a",
        Some(r#"{"type":"set_model","provider":"ghost","modelId":"missing"}"#),
        &[],
    )
    .await;
    assert_eq!(invalid.status, StatusCode::INTERNAL_SERVER_ERROR);
    let create = |model: Option<(&str, &str)>| {
        let mut body = json!({"cwd": project.to_string_lossy(), "type":"ensure_session"});
        if let Some((provider, model_id)) = model {
            body["provider"] = json!(provider);
            body["modelId"] = json!(model_id);
        }
        body.to_string()
    };
    let body = create(None);
    let created = call(router.clone(), "POST", "/api/agent/new", Some(&body), &[]).await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    assert_eq!(
        created.json()["model"],
        json!({"provider":"second","modelId":"model-b"})
    );

    // 草稿显式选另一个模型后，后续新会话也跟随它。
    let body = create(Some(("first", "model-a")));
    let created = call(router, "POST", "/api/agent/new", Some(&body), &[]).await;
    assert_eq!(created.status, StatusCode::OK, "{}", created.text());
    let router = app_with_two_models(&root, &project, &agent_dir);
    let models = get(router, "/api/models").await.json();
    assert_eq!(
        models["defaultModel"],
        json!({"provider":"first","modelId":"model-a"})
    );
    let settings: Value =
        serde_json::from_str(&std::fs::read_to_string(settings_path).unwrap()).unwrap();
    assert_eq!(settings["customSetting"], true);

    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
    std::fs::remove_dir_all(&project).ok();
}

/// 草稿选择的模型已被移除时，不能静默创建会话用其他模型代答。
#[tokio::test]
async fn new_session_rejects_an_unavailable_explicit_model() {
    let root = fixture_root("newmodel-unavailable");
    let agent_dir = fixture_root("newmodel-unavailable-agent");
    let router = app_with_two_models(&root, &root, &agent_dir);
    let body = json!({"cwd":root,"type":"prompt","message":"你好","provider":"removed","modelId":"missing"});
    let reply = call(
        router.clone(),
        "POST",
        "/api/agent/new",
        Some(&body.to_string()),
        &[],
    )
    .await;
    assert_eq!(reply.status, StatusCode::BAD_REQUEST, "{}", reply.text());
    assert_eq!(reply.json()["code"], "prompt_rejected");
    assert_eq!(reply.json()["accepted"], false);
    assert_eq!(
        get(router, "/api/sessions").await.json()["sessions"],
        json!([])
    );
    assert!(!agent_dir.join("settings.json").exists());
    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
}

/// `provider` / `modelId` 必须成对出现，只给一个要 400。
///
/// 与 pi 一致（`tools/pi-contract/raw/agent_new.js`）：
/// `if (m && !o || !m && o) throw Error("provider and modelId must be provided together")`。
/// 静默容忍半个参数会让「选了模型却没生效」更难定位。
#[tokio::test]
async fn new_session_rejects_a_half_specified_model() {
    let root = fixture_root("newmodel-half");
    let agent_dir = fixture_root("newmodel-half-agent");
    let project = fixture_root("newmodel-half-project");
    let router = app_with_two_models(&root, &project, &agent_dir);

    for body in [
        json!({ "cwd": project.to_string_lossy(), "type": "ensure_session", "provider": "second" }),
        json!({ "cwd": project.to_string_lossy(), "type": "ensure_session", "modelId": "model-b" }),
    ] {
        let reply = call(
            router.clone(),
            "POST",
            "/api/agent/new",
            Some(body.to_string().as_str()),
            &[],
        )
        .await;
        assert_eq!(
            reply.status,
            StatusCode::BAD_REQUEST,
            "半个参数必须 400：{body}"
        );
        assert!(
            reply.text().contains("must be provided together"),
            "错误文案要说明原因：{}",
            reply.text()
        );
    }

    std::fs::remove_dir_all(&root).ok();
    std::fs::remove_dir_all(&agent_dir).ok();
    std::fs::remove_dir_all(&project).ok();
}
