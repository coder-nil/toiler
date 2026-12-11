import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { createJiti } from "jiti";

const jiti = createJiti(import.meta.url);
const { gitOperationEntries, gitOperationError, recordGitOperation, subscribeGitOperations } =
  await jiti.import("../lib/git-operation-log.ts");

const read = (path) => readFile(new URL(`../${path}`, import.meta.url), "utf8");

test("操作日志按仓库隔离，最新结果在前，重新订阅仍能读取同一份记录", () => {
  let updates = 0;
  const unsubscribe = subscribeGitOperations(() => { updates++; });
  recordGitOperation("/repo-a", { label: "git.commit", status: "success" });
  const afterCommit = gitOperationEntries("/repo-a");
  recordGitOperation("/repo-b", { label: "git.stage", status: "success" });
  assert.equal(gitOperationEntries("/repo-a"), afterCommit);
  unsubscribe();
  recordGitOperation("/repo-a", { label: "git.push", status: "failure", detail: "remote rejected" });
  assert.equal(updates, 2);
  assert.deepEqual(gitOperationEntries("/repo-a").map(({ label, status }) => [label, status]),
    [["git.push", "failure"], ["git.commit", "success"]]);
  assert.equal(gitOperationEntries("/repo-b").length, 1);
  assert.equal(gitOperationEntries("/repo-c").length, 0);
});

test("限制单仓库日志条数及诊断长度，不记录错误中回显的凭据", () => {
  for (let i = 0; i < 105; i++) {
    recordGitOperation("/repo-limit", { label: "git.fetch", status: "failure", target: String(i), detail: "x".repeat(4500) });
  }
  const entries = gitOperationEntries("/repo-limit");
  assert.equal(entries.length, 100);
  assert.equal(entries[0].target, "104");
  assert.equal(entries[0].detail.length, 4000);
  assert.equal(entries.at(-1).target, "5");
  assert.equal(gitOperationError(new Error("git: token-secret rejected by 'https://name:pass@example.com/repo?token=other#ref'"), "token-secret"),
    "git: •••• rejected by 'https://example.com/repo'");
});

test("工作区的宽窄布局都在提交历史旁提供日志，结果不再插入操作区", async () => {
  const [workspace, styles, panel, history] = await Promise.all([
    read("components/GitWorkspace.tsx"), read("components/GitWorkspace.module.css"),
    read("components/GitPanel.tsx"), read("components/GitHistoryPanel.tsx"),
  ]);
  assert.match(workspace, /const LOWER_PANES = \["history", "log"\]/);
  assert.match(workspace, /const PANES = \["changes", "diff", \.\.\.LOWER_PANES\]/);
  assert.match(workspace, /className=\{styles\.history\} hidden=\{lowerPane !== "history"\}/);
  assert.match(workspace, /className=\{styles\.log\} hidden=\{lowerPane !== "log"\}/);
  assert.match(styles, /\.body:not\(\[data-pane="history"\]\):not\(\[data-pane="log"\]\) \.lower \{ display:none; \}/);
  assert.doesNotMatch(panel, /pullNotice|versionResult/);
  assert.match(panel, /recordGitOperation\(cwd, \{ \.\.\.operation, status: "success",\s*detail: action === "pull"[^\n]*git\.pullRestored/);
  assert.match(panel, /recordGitOperation\(cwd, \{ label, status: "success", target: data\.tag, detail: t\("git\.versionUpgradeDone"/);
  assert.doesNotMatch(history, /className=\{styles\.action(?:Error|Status)\}/);
});
