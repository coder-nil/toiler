//! 普通拉取优先走 Git 原生合并；只有 Git 明确保护本地文件时才备份并重试。

use std::path::Path;

use serde::Serialize;

use super::{
    conflicts, err, operation_in_progress, run_git, GitError, ACTION_TIMEOUT, STATUS_TIMEOUT,
};

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Recovery {
    pub stage: &'static str,
    pub backup: Option<String>,
}

fn is_overwrite_error(error: &GitError) -> bool {
    error.message.lines().any(|line| {
        let line = line.strip_prefix("error: ").unwrap_or(line);
        line == "Your local changes to the following files would be overwritten by merge:"
            || line == "The following untracked working tree files would be overwritten by merge:"
            || (line.starts_with("Entry '") && line.ends_with("' not uptodate. Cannot merge."))
    })
}

fn stop(error: GitError, stage: &'static str, backup: Option<String>) -> GitError {
    GitError {
        pull_recovery: Some(Recovery { stage, backup }),
        ..error
    }
}

/// 调用方持有仓库锁。用 stash 对象 ID 恢复，而不是假设第一条仍是本次备份。
/// 即使恢复成功也保留备份：外部 Git 进程可能调整 stash 顺序，不自动删除任何条目。
pub(super) fn run(
    root: &Path,
    rebase: bool,
    mut pull: impl FnMut() -> Result<(), GitError>,
) -> Result<Option<String>, GitError> {
    match pull() {
        Ok(()) => return Ok(None),
        Err(error) if rebase || !is_overwrite_error(&error) => return Err(error),
        Err(_) => {}
    }

    let prepare = |error| stop(error, "backup", None);
    if operation_in_progress(root).is_some() || !conflicts::paths(root).map_err(prepare)?.is_empty()
    {
        return Err(prepare(err(
            "Finish the current Git operation before pulling again",
        )));
    }
    let label = format!("Toiler pull backup {}", uuid::Uuid::new_v4());
    let saved = run_git(
        root,
        &["stash", "push", "--include-untracked", "--message", &label],
        ACTION_TIMEOUT,
    );
    // stash push 可能已经写入对象、但在清理工作区时失败。仍尝试找到本次备份，
    // 并在这种情况下停下来，不在可能只清理了一部分的工作区重试。
    let entries = run_git(
        root,
        &["stash", "list", "--format=%H%x00%gs"],
        STATUS_TIMEOUT,
    )
    .map_err(prepare)?;
    let backup = entries.lines().find_map(|line| {
        let (hash, subject) = line.split_once('\0')?;
        subject.ends_with(&label).then(|| hash.to_owned())
    });
    if let Err(error) = saved {
        return Err(stop(error, "backup", backup));
    }
    let backup = backup.ok_or_else(|| prepare(err("Could not identify the pull backup")))?;
    let status = run_git(
        root,
        &[
            "status",
            "--porcelain=v1",
            "--untracked-files=all",
            "--ignore-submodules=none",
        ],
        STATUS_TIMEOUT,
    )
    .map_err(|error| stop(error, "backup", Some(backup.clone())))?;
    if !status.is_empty() {
        return Err(stop(
            err("Some local changes could not be set aside"),
            "backup",
            Some(backup),
        ));
    }
    pull().map_err(|error| stop(error, "pull", Some(backup.clone())))?;
    run_git(
        root,
        &["stash", "apply", "--index", &backup],
        ACTION_TIMEOUT,
    )
    .map_err(|error| stop(error, "restore", Some(backup.clone())))?;
    Ok(Some(backup))
}
