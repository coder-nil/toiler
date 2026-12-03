//! 命名远端的本地配置与面板显式选址；不改变分支的上游配置。

use super::{
    err, require_str, run_git, run_remote_action_for_url, GitError, ACTION_TIMEOUT, STATUS_TIMEOUT,
};
use crate::git_credentials::CredentialStore;
use serde_json::Value;
use std::path::Path;

pub(super) fn names(root: &Path) -> Result<Vec<String>, GitError> {
    Ok(run_git(root, &["remote"], STATUS_TIMEOUT)?
        .lines()
        .map(str::to_owned)
        .collect())
}

pub(super) fn current_branch(root: &Path) -> Option<String> {
    run_git(root, &["branch", "--show-current"], STATUS_TIMEOUT)
        .ok()
        .filter(|branch| !branch.is_empty())
}

pub(super) fn branch_config(root: &Path, branch: &str, key: &str) -> Option<String> {
    config(root, &format!("branch.{branch}.{key}"))
}

fn config(root: &Path, key: &str) -> Option<String> {
    run_git(root, &["config", "--get", "--", key], STATUS_TIMEOUT)
        .ok()
        .filter(|value| !value.is_empty())
}

pub(super) fn configured_url(root: &Path, name: &str) -> Option<String> {
    run_git(
        root,
        &["config", "--get-all", "--", &format!("remote.{name}.url")],
        STATUS_TIMEOUT,
    )
    .ok()
    .and_then(|urls| urls.lines().next().map(str::to_owned))
}

pub(super) fn fetch_url(root: &Path, name: &str) -> Result<String, GitError> {
    run_git(root, &["remote", "get-url", "--", name], STATUS_TIMEOUT)
}

pub(super) fn push_url(root: &Path, name: &str) -> Result<String, GitError> {
    let urls = run_git(
        root,
        &["remote", "get-url", "--push", "--all", "--", name],
        STATUS_TIMEOUT,
    )?;
    let mut urls = urls.lines().filter(|url| !url.is_empty());
    let url = urls
        .next()
        .ok_or_else(|| err("The push remote has no URL"))?;
    if urls.next().is_some() {
        return Err(err("The push remote has multiple destinations"));
    }
    Ok(url.to_owned())
}

pub(super) fn requested_name(body: &Value) -> Result<Option<&str>, GitError> {
    match body.get("remoteName") {
        None => Ok(None),
        Some(Value::String(name)) => Ok(Some(name)),
        Some(_) => Err(err("Invalid remote name")),
    }
}

fn validate_name(root: &Path, name: &str) -> Result<(), GitError> {
    if name.is_empty() || name.starts_with('-') || name.trim() != name {
        return Err(err("Invalid remote name"));
    }
    run_git(
        root,
        &["check-ref-format", &format!("refs/remotes/{name}/HEAD")],
        STATUS_TIMEOUT,
    )
    .map_err(|_| err("Invalid remote name"))?;
    Ok(())
}

pub(super) fn validate_url(url: &str) -> Result<(), GitError> {
    // 只接受 Git 的常用传输与路径，不允许远程助手语法或能改变参数解释的内容。
    let standard_scheme = match url.split_once("://") {
        Some((scheme, _)) => matches!(scheme, "http" | "https" | "ssh" | "git" | "file"),
        None => !url.contains("::"),
    };
    if url.is_empty()
        || url.starts_with('-')
        || url.chars().any(char::is_control)
        || !standard_scheme
    {
        return Err(err("Unsupported Git remote URL"));
    }
    Ok(())
}

pub(super) fn edit(root: &Path, action: &str, name: &str, body: &Value) -> Result<(), GitError> {
    validate_name(root, name)?;
    match action {
        "remove_remote" => run_git(root, &["remote", "remove", "--", name], ACTION_TIMEOUT)?,
        _ => {
            let url = require_str(body, "remoteUrl")?.trim();
            validate_url(url)?;
            let subcommand = if action == "add_remote" {
                "add"
            } else {
                "set-url"
            };
            run_git(
                root,
                &["remote", subcommand, "--", name, url],
                ACTION_TIMEOUT,
            )?
        }
    };
    Ok(())
}

pub(super) fn bound_credentials<'a>(body: &'a Value, url: &str) -> Result<&'a Value, GitError> {
    if body.get("credential").is_some_and(|value| !value.is_null())
        && body.get("credentialRemote").and_then(Value::as_str) != Some(url)
    {
        return Err(err("The remote URL changed or the panel credential is not for this destination; refresh and try again"));
    }
    Ok(body)
}

pub(super) fn network(root: &Path, action: &str, name: &str, body: &Value) -> Result<(), GitError> {
    if name.starts_with('-') || !names(root)?.iter().any(|candidate| candidate == name) {
        return Err(err("The selected remote is not configured"));
    }
    let store = CredentialStore::default();
    if matches!(action, "push_tag" | "push_tags") {
        let url = push_url(root, name)?;
        validate_url(&url)?;
        let body = bound_credentials(body, &url)?;
        let tag;
        let args = if action == "push_tag" {
            tag = format!(
                "refs/tags/{}",
                super::require_existing_tag(root, require_str(body, "tag")?)?
            );
            vec![
                "push",
                "--no-follow-tags",
                "--recurse-submodules=no",
                "--",
                name,
                &tag,
            ]
        } else {
            vec!["push", "--tags", "--recurse-submodules=no", "--", name]
        };
        return run_remote_action_for_url(root, &args, body, &store, Some(&url));
    }
    if action == "push" {
        return Err(err("A push preview is required when selecting a remote"));
    }
    let url = fetch_url(root, name)?;
    validate_url(&url)?;
    let body = bound_credentials(body, &url)?;
    let source;
    let args = if action == "pull" {
        let branch = current_branch(root).ok_or_else(|| err("No local branch is checked out"))?;
        source = if branch_config(root, &branch, "remote").as_deref() == Some(name) {
            branch_config(root, &branch, "merge").unwrap_or_else(|| format!("refs/heads/{branch}"))
        } else {
            format!("refs/heads/{branch}")
        };
        run_git(root, &["check-ref-format", &source], STATUS_TIMEOUT)?;
        let mode = if body.get("rebase").and_then(Value::as_bool) == Some(true) {
            "--rebase"
        } else {
            "--no-rebase"
        };
        let mut args = vec!["pull", mode, "--no-recurse-submodules"];
        if mode == "--no-rebase" {
            args.push("--no-autostash");
        }
        args.extend(["--", name, &source]);
        args
    } else {
        vec!["fetch", "--prune", "--no-recurse-submodules", "--", name]
    };
    run_remote_action_for_url(root, &args, body, &store, Some(&url))
}
