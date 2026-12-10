//! 桌面 Git 版本升级。模型模式只在预览阶段调用默认模型，不把写工具交给模型。

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::Json;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::gitsvc;
use crate::oneshot;
use crate::security;
use crate::state::AppState;
use crate::version_bump::{self, model, BumpError, UpgradeRequest};

#[derive(Debug, Deserialize)]
pub struct UpgradeParams {
    cwd: String,
}

fn error(status: StatusCode, message: impl Into<String>) -> Response {
    (status, Json(json!({ "error": message.into() }))).into_response()
}

/// `POST /api/version-upgrade?cwd=…`
pub async fn upgrade(
    State(state): State<AppState>,
    headers: HeaderMap,
    Query(params): Query<UpgradeParams>,
    Json(request): Json<UpgradeRequest>,
) -> Response {
    let policy = state.trust();
    if !security::is_trusted_api_request(
        &axum::http::Method::POST,
        "/api/version-upgrade",
        &headers,
        policy,
    ) {
        return error(StatusCode::FORBIDDEN, "不受信任的请求来源");
    }
    // 桌面 WebView 也使用回环 Origin；用代理标记而不是 Origin 区分手机和隧道。
    if !policy
        .desktop_api_origin
        .as_deref()
        .is_some_and(|s| !s.trim().is_empty())
        || headers.contains_key(super::reveal::REMOTE_CLIENT_HEADER)
    {
        return error(
            StatusCode::FORBIDDEN,
            "版本升级只在桌面窗口提供，手机与隧道不支持",
        );
    }

    let cwd = params.cwd.trim();
    if cwd.is_empty() {
        return error(StatusCode::BAD_REQUEST, "缺少项目目录");
    }
    let path = PathBuf::from(cwd);
    if !path.is_absolute() {
        return error(StatusCode::BAD_REQUEST, "项目路径必须是绝对路径");
    }
    if !path.is_dir() {
        return error(StatusCode::BAD_REQUEST, "项目目录不存在");
    }
    if !state.roots().allows_real(&path) {
        state.sync_allowed_roots();
        if !state.roots().allows_real(&path) {
            return error(StatusCode::FORBIDDEN, "项目目录不在允许访问的范围内");
        }
    }
    let root = match tokio::task::spawn_blocking(move || gitsvc::repository_root(&path)).await {
        Ok(Some(root)) => root,
        Ok(None) => return error(StatusCode::BAD_REQUEST, "不是 Git 仓库"),
        Err(_) => return error(StatusCode::INTERNAL_SERVER_ERROR, "无法解析 Git 仓库"),
    };
    if !state.roots().allows_real(&root) {
        return error(StatusCode::FORBIDDEN, "Git 仓库根目录不在允许访问的范围内");
    }

    let result = if request.use_model && request.dry_run {
        model_preview(&state, root, request.level).await
    } else {
        in_repository(root, move |root| {
            if request.use_model {
                state.inner.version_plans.apply(root, &request)
            } else {
                version_bump::upgrade(root, &request)
            }
        })
        .await
    };
    match result {
        Ok(value) => Json(value).into_response(),
        Err((status, message)) => error(status, message),
    }
}

type RouteResult<T> = Result<T, (StatusCode, String)>;

async fn in_repository<T: Send + 'static>(
    root: PathBuf,
    run: impl FnOnce(&Path) -> Result<T, BumpError> + Send + 'static,
) -> RouteResult<T> {
    tokio::task::spawn_blocking(move || {
        let lock = gitsvc::repo_lock(&root);
        let _guard = lock
            .lock()
            .map_err(|_| (StatusCode::CONFLICT, "仓库正在执行其它操作".into()))?;
        run(&root).map_err(|e| (StatusCode::BAD_REQUEST, e.0))
    })
    .await
    .map_err(|e| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("版本升级失败：{e}"),
        )
    })?
}

async fn model_preview(
    state: &AppState,
    root: PathBuf,
    level: version_bump::Level,
) -> RouteResult<Value> {
    let missing_model = || {
        (
            StatusCode::BAD_REQUEST,
            "请先在设置中配置可用的默认模型，再生成升级方案".into(),
        )
    };
    let _gate = state
        .inner
        .version_plans
        .preview_gate
        .try_lock()
        .map_err(|_| {
            (
                StatusCode::CONFLICT,
                "正在生成其他版本升级方案，请稍后再试".into(),
            )
        })?;
    let discovery = in_repository(root.clone(), model::discover).await?;
    let (provider, id) = state.default_model_ref().ok_or_else(missing_model)?;
    let catalog = state.catalog();
    let model = catalog
        .model_for(&provider, &id)
        .ok_or_else(missing_model)?;
    let runtime = catalog
        .providers
        .iter()
        .find(|p| p.id() == provider)
        .ok_or_else(missing_model)?;
    let key = super::git::resolve_key(state, &provider);
    let complete = |system, input, max_tokens| {
        let runtime = runtime.clone();
        let key = key.clone();
        async move {
            let timeout = Duration::from_secs(90);
            let context = oneshot::prompt_context(input, Some(system));
            let reply = tokio::time::timeout(
                timeout,
                oneshot::complete_with_context(runtime, model, key, &context, max_tokens, timeout),
            )
            .await;
            match reply {
                Ok(Ok(reply)) if reply.stop_reason == rpi_ai::types::StopReason::Stop => {
                    Ok(reply.text)
                }
                _ => Err((
                    StatusCode::BAD_GATEWAY,
                    "模型未能完成版本升级分析，请检查默认模型或改用规则模式".into(),
                )),
            }
        }
    };
    let selection = complete(model::SELECT_PROMPT, discovery.prompt(level), 2048).await?;
    let context = in_repository(root.clone(), move |root| {
        discovery.read_selection(root, &selection)
    })
    .await?;
    let proposal = complete(model::EDIT_PROMPT, context.prompt(level), 8192).await?;
    let prepared = in_repository(root, move |root| context.prepare(root, level, &proposal)).await?;
    Ok(state.inner.version_plans.remember(prepared))
}
