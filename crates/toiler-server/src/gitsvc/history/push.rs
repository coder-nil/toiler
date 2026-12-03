//! 推送预览只比较本地引用；确认时检查并合并实际推送目标的新提交，再非强制推送。

use super::{
    configured_author_email, head_branch, read, refs_action, resolve_commit, unfiltered, Summary,
    PAGE_SIZE,
};
use crate::git_credentials::CredentialStore;
use crate::gitsvc::{
    conflicts, credential_kind, err, operation_in_progress, remotes, repo_lock, resolve_credential,
    run_git, run_network, run_remote_action_for_url, GitError, PushMergeError, ACTION_TIMEOUT,
};
use serde::Serialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::path::Path;

const LOCAL: &str = "refs/heads/";
const STALE: &str = "The push target or commits changed; reload the push preview and try again";

struct Target {
    branch: String,
    remote: String,
    target_branch: String,
    url: String,
    head: String,
    base: Option<String>,
}

impl Target {
    fn resolve(root: &Path, selected: Option<&str>) -> Result<Self, GitError> {
        let reference = head_branch(root).ok_or_else(|| err("No local branch is checked out"))?;
        let branch = reference
            .strip_prefix(LOCAL)
            .ok_or_else(|| err("No local branch is checked out"))?;
        let head = resolve_commit(root, &reference)
            .map_err(|_| err("The checked-out branch has no commits"))?;
        let raw = read(
            root,
            &[
                "for-each-ref",
                "--format=%(upstream:remotename)%00%(upstream:remoteref)%00%(upstream)",
                &reference,
            ],
        )?;
        let mut upstream = raw.lines().next().unwrap_or_default().split('\0');
        let upstream_remote = upstream.next().unwrap_or_default();
        let upstream_branch = upstream.next().and_then(|value| value.strip_prefix(LOCAL));
        let upstream_ref = upstream.next().filter(|value| !value.is_empty());
        let remotes = refs_action::remotes(root)?;
        let config = |key: &str| {
            read(root, &["config", "--get", key])
                .ok()
                .and_then(|value| {
                    value
                        .lines()
                        .next()
                        .filter(|value| !value.is_empty())
                        .map(str::to_owned)
                })
        };
        let remote = selected
            .map(str::to_owned)
            .or_else(|| config(&format!("branch.{branch}.pushRemote")))
            .or_else(|| config("remote.pushDefault"))
            .or_else(|| {
                (!upstream_remote.is_empty() && upstream_remote != ".")
                    .then(|| upstream_remote.to_owned())
            })
            .or_else(|| {
                remotes
                    .iter()
                    .find(|name| name.as_str() == "origin")
                    .cloned()
            })
            .or_else(|| (remotes.len() == 1).then(|| remotes[0].clone()))
            .ok_or_else(|| err("No push remote is configured for this branch"))?;
        if remote.starts_with('-') || !remotes.contains(&remote) {
            return Err(err("The push remote is not configured"));
        }
        // 不使用可能指向多分支/标签的默认 refspec。远端与上游一致时保留上游分支名。
        let tracks_upstream = remote == upstream_remote && upstream_branch.is_some();
        let target_branch = if tracks_upstream {
            upstream_branch.unwrap_or(branch)
        } else {
            branch
        };
        let tracking_ref = format!("refs/remotes/{remote}/{target_branch}");
        let base = resolve_commit(
            root,
            if tracks_upstream {
                upstream_ref.unwrap_or(&tracking_ref)
            } else {
                &tracking_ref
            },
        )
        .ok();
        let url = remotes::push_url(root, &remote)?;
        if selected.is_some() {
            remotes::validate_url(&url)?;
        }
        Ok(Self {
            branch: branch.into(),
            remote,
            target_branch: target_branch.into(),
            url,
            head,
            base,
        })
    }

    fn token(&self) -> String {
        let fields = [
            &self.branch,
            &self.remote,
            &self.target_branch,
            &self.url,
            &self.head,
        ];
        let mut digest = Sha256::new();
        for field in fields {
            digest.update(field.as_bytes());
            digest.update([0]);
        }
        digest.update(self.base.as_deref().unwrap_or_default().as_bytes());
        format!("{:x}", digest.finalize())
    }

    fn uses_panel_credential(&self, root: &Path, selected: Option<&str>) -> bool {
        self.remote == selected.unwrap_or("origin")
            && remotes::fetch_url(root, &self.remote).is_ok_and(|url| url == self.url)
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Preview {
    branch: String,
    remote: String,
    target_branch: String,
    token: String,
    has_tracking_ref: bool,
    uses_panel_credential: bool,
    commits: Vec<Summary>,
    next_offset: Option<usize>,
}

pub(crate) fn preview(
    root: &Path,
    offset: usize,
    expected: Option<&str>,
    selected: Option<&str>,
) -> Result<Preview, GitError> {
    if offset > (i32::MAX as usize) - PAGE_SIZE || (offset != 0 && expected.is_none()) {
        return Err(err("Invalid push preview offset"));
    }
    let lock = repo_lock(root);
    let _guard = lock.lock().unwrap_or_else(|error| error.into_inner());
    let target = Target::resolve(root, selected)?;
    let token = target.token();
    if expected.is_some_and(|expected| expected != token) {
        return Err(err(STALE));
    }
    let own_email = configured_author_email(root);
    let mut commits = unfiltered(
        root,
        &target.head,
        target.base.as_deref(),
        offset,
        own_email.as_deref(),
    )?;
    let next_offset = (commits.len() > PAGE_SIZE).then_some(offset + PAGE_SIZE);
    commits.truncate(PAGE_SIZE);
    Ok(Preview {
        token,
        uses_panel_credential: target.uses_panel_credential(root, selected),
        branch: target.branch,
        remote: target.remote,
        target_branch: target.target_branch,
        has_tracking_ref: target.base.is_some(),
        commits,
        next_offset,
    })
}

/// 只读取待推分支。读取已生效的 push URL，不使用可能指向另一仓库的 fetch URL。
fn incoming_tip(
    root: &Path,
    target: &Target,
    body: &Value,
    store: &CredentialStore,
) -> Result<Option<String>, GitError> {
    let url = &target.url;
    remotes::validate_url(url)?;
    // `get-url --push` 已应用地址改写；拒绝 Git 把这个地址再次映射到其它仓库。
    if read(root, &["ls-remote", "--get-url", "--", url])?.trim_end() != *url {
        return Err(err("The effective push URL is rewritten when fetching; merge from the push destination manually"));
    }
    let credential = resolve_credential(store, Some(url), credential_kind(Some(url)), body)?;
    let reference = format!("{LOCAL}{}", target.target_branch);
    let refs = run_network(
        root,
        &["ls-remote", "--refs", "--", url, &reference],
        credential.clone(),
        Some(url),
    )?;
    let Some(tip) = refs.lines().find_map(|line| {
        let (oid, name) = line.split_once('\t')?;
        (name == reference).then_some(oid)
    }) else {
        // 同一个远程上可能根本没有这个分支；按普通的新分支推送处理。
        return Ok(None);
    };
    if !matches!(tip.len(), 40 | 64) || !tip.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(err("The push destination returned an invalid commit ID"));
    }
    if resolve_commit(root, tip).is_err() {
        // 固定本次看到的提交，不借用可能由外部 Git 更新的 FETCH_HEAD，
        // 也不把 publish URL 的分支写进 fetch URL 的远程跟踪引用。
        run_network(
            root,
            &[
                "fetch",
                "--no-write-fetch-head",
                "--no-tags",
                "--no-recurse-submodules",
                "--no-prune",
                "--refmap=",
                "--",
                url,
                tip,
            ],
            credential,
            Some(url),
        )?;
    }
    let range = format!("{}..{tip}", target.head);
    Ok((read(root, &["rev-list", "--count", &range])?.trim_end() != "0").then(|| tip.to_owned()))
}

fn check_worktree(root: &Path) -> Result<(), GitError> {
    if operation_in_progress(root).is_some() || !conflicts::paths(root)?.is_empty() {
        return Err(err(
            "Finish or abort the current Git operation and resolve conflicts before pushing",
        ));
    }
    Ok(())
}

/// 调用方已持有仓库锁。只允许本次确认的提交与实际目标的提交参与自动合并。
pub(crate) fn confirm(root: &Path, body: &Value, expected: &str) -> Result<(), GitError> {
    check_worktree(root)?;
    let selected = remotes::requested_name(body)?;
    let target = Target::resolve(root, selected)?;
    if target.token() != expected {
        return Err(err(STALE));
    }
    if body.get("credential").is_some_and(|value| !value.is_null())
        && !target.uses_panel_credential(root, selected)
    {
        return Err(err("The panel credential is not for this push destination"));
    }
    if selected.is_some() {
        remotes::bound_credentials(body, &target.url)?;
    }
    let store = CredentialStore::default();
    let incoming = incoming_tip(root, &target, body, &store)?;
    if Target::resolve(root, selected)?.token() != expected {
        return Err(err(STALE));
    }
    check_worktree(root)?;
    let head = if let Some(tip) = incoming {
        // 禁用自动搁置和忽略文件覆盖；如果 Git 拒绝继续，保留工作区供用户处理。
        run_git(
            root,
            &[
                "merge",
                "--ff",
                "--no-edit",
                "--commit",
                "--no-squash",
                "--no-autostash",
                "--no-overwrite-ignore",
                &tip,
            ],
            ACTION_TIMEOUT,
        )
        .map_err(|mut error| {
            error.push_merge_error = Some(
                if operation_in_progress(root) == Some("merge")
                    && conflicts::paths(root).is_ok_and(|paths| !paths.is_empty())
                {
                    PushMergeError::Conflict
                } else {
                    PushMergeError::Blocked
                },
            );
            error
        })?;
        let merged = Target::resolve(root, selected)?;
        if merged.branch != target.branch
            || merged.remote != target.remote
            || merged.url != target.url
            || merged.target_branch != target.target_branch
        {
            return Err(err(STALE));
        }
        let parents = read(root, &["rev-list", "--parents", "-1", &merged.head])?;
        if merged.head != tip
            && parents.trim_end() != format!("{} {} {tip}", merged.head, target.head)
        {
            return Err(err(STALE));
        }
        check_worktree(root)?;
        merged.head
    } else {
        target.head
    };
    let refspec = format!("{head}:{LOCAL}{}", target.target_branch);
    run_remote_action_for_url(
        root,
        // 检查与推送之间远端仍可能变化；不能强推，也不循环合并。
        &[
            "push",
            "--porcelain",
            "--no-force",
            "--no-follow-tags",
            "--recurse-submodules=no",
            "--",
            &target.remote,
            &refspec,
        ],
        body,
        &store,
        Some(&target.url),
    )
}
