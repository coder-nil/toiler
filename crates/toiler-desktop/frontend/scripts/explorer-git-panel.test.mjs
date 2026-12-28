import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { createJiti } from "jiti";

const jiti = createJiti(import.meta.url);
const { subscribeToWindowForeground } = await jiti.import("../lib/window-foreground.ts");
const { getGitWorkspaceSplitBounds } = await jiti.import("../lib/panel-layout.ts");
const { PRIMARY_SHORTCUT_BINDINGS, KEYBOARD_SHORTCUTS, matchesPrimaryShortcut } = await jiti.import("../lib/keyboard-shortcuts.ts");
const { zhCNLocale } = await jiti.import("../lib/i18n/messages/zh-CN.ts");
const { enLocale } = await jiti.import("../lib/i18n/messages/en.ts");

const read = (path) => readFile(new URL(`../${path}`, import.meta.url), "utf8");
const sidebar = await read("components/SessionSidebar.tsx");
const shell = await read("components/AppShell.tsx");
const panel = await read("components/GitPanel.tsx");
const remoteControls = await read("components/GitRemoteControls.tsx");
const pushDialog = await read("components/GitPushDialog.tsx");
const workspace = await read("components/GitWorkspace.tsx");
const repositoryPicker = await read("components/GitRepositoryPicker.tsx");
const history = await read("components/GitHistoryPanel.tsx");
const conflictEditor = await read("components/GitConflictEditor.tsx");
const explorer = sidebar.match(/<section className=\{styles\.explorer\}[\s\S]*?<\/section>/)?.[0];

test("Ctrl/Cmd+G 从当前文件浏览器目录查找仓库，已打开工作区时直接关闭", () => {
  assert.equal(PRIMARY_SHORTCUT_BINDINGS.toggleGitWorkspace.code, "KeyG");
  const item = KEYBOARD_SHORTCUTS.find((shortcut) => shortcut.id === "toggle-git-workspace");
  assert.ok(item);
  assert.equal(item.group, "global");
  assert.deepEqual(item.combos, [["Ctrl/Cmd", "G"]]);
  assert.ok(zhCNLocale.messages[item.labelKey]);
  assert.ok(enLocale.messages[item.labelKey]);
  const evt = { key: "g", code: "KeyG", metaKey: true, ctrlKey: false, altKey: false, shiftKey: false };
  assert.equal(matchesPrimaryShortcut(evt, "toggleGitWorkspace"), true);
  assert.equal(matchesPrimaryShortcut({ ...evt, shiftKey: true }, "toggleGitWorkspace"), false);
  assert.equal(matchesPrimaryShortcut({ ...evt, metaKey: false, ctrlKey: true }, "toggleGitWorkspace"), true);
  assert.match(shell, /const gitShortcutCwd = activeCwd \?\? selectedSession\?\.cwd \?\? newSessionCwd/);
  assert.match(shell, /onToggleGitWorkspace: handleGitShortcut/);
  assert.match(shell, /if \(gitWorkspace\) \{\s*closeGitWorkspace\(\);\s*return;\s*\}/);
  assert.match(shell, /fetch\(`\/api\/files\/\$\{encodeFilePathForApi\(cwd\)\}\?type=git-repositories`/);
});

test("快捷键在多仓库时弹出目录选择，单仓库直达，未发现仓库保留原入口", () => {
  assert.match(shell, /if \(request\.signal\.aborted\) return;\s*if \(repositories\.length > 1\) \{\s*setGitRepositoryChoices\(\{ cwd, repositories, truncated \}\);/);
  assert.match(shell, /toggleGitWorkspace\(repository && repository\.relativePath !== "\." \? repository\.path : cwd, cwd\)/);
  assert.match(shell, /gitRepositoryChoices\.cwd === gitShortcutCwd && \(\s*<GitRepositoryPicker/);
  assert.match(shell, /onSelect=\{\(repository\) => \{[\s\S]*?toggleGitWorkspace\(repository\.relativePath === "\." \? cwd : repository\.path, cwd\)/);
  assert.match(repositoryPicker, /showModal\(\)/);
  assert.match(repositoryPicker, /onCancel=\{\(event\) => \{ event\.preventDefault\(\); cancel\(\); \}\}/);
  assert.match(repositoryPicker, /repositories\.map\(\(repository\)[\s\S]*?onSelect\(repository\)/);
});

test("仓库选择弹窗的 Esc 不触发全局中断对话", async () => {
  const shortcuts = await read("hooks/useKeyboardShortcuts.ts");
  assert.match(shortcuts, /closest\("[^"\n]*\[data-git-repository-picker\][^"\n]*"\)\) return;[\s\S]*?if \(e\.key === "Escape"\)/);
});

test("侧栏项目和子仓库入口打开同一个 Git 工作区，不替换文件树", () => {
  assert.ok(explorer);
  assert.match(explorer, /onClick=\{toggleGitPanel\}\s+title=\{t\("gitWorkspace\.title"\)\}\s+pressed=\{gitPanelOpen\}/);
  assert.match(explorer, /onOpenRepositoryGitPanel=\{openRepositoryGitPanel\}/);
  assert.match(sidebar, /if \(explorerCwd\) onToggleGitWorkspace\(cwd, explorerCwd\)/);
  assert.doesNotMatch(explorer, /<GitPanel\b|hidden=\{gitPanelOpen\}|openUploadPicker/);
});

test("Git 工作区整层隐藏聊天，保留聊天布局及返回入口", () => {
  const chat = shell.match(/<div inert=\{Boolean\(gitWorkspace\)\}[\s\S]*?(?=\{gitWorkspace && <GitWorkspace)/)?.[0];
  assert.ok(chat);
  assert.match(chat, /gitWorkspace \? \{ position: "absolute", inset: 0, opacity: 0, pointerEvents: "none" \}/);
  assert.match(chat, /<ChatWindow\b/);
  assert.match(workspace, /onClick=\{onClose\}[\s\S]*?gitWorkspace\.back/);
});

test("Git 工作区打开时，全局 Esc 放行给本地处理器而不中断对话", async () => {
  const shortcuts = await read("hooks/useKeyboardShortcuts.ts");
  assert.match(shell, /useGlobalKeyboardShortcuts\(\{[\s\S]*?gitWorkspaceOpen: Boolean\(gitWorkspace\)/);
  assert.match(shortcuts, /if \(e\.key === "Escape"\) \{\s*\/\/[^\n]*\n\s*if \(gitWorkspaceOpen \|\| !globalAbortHandler\) return;[\s\S]*?e\.preventDefault\(\);\s*globalAbortHandler\(\);/);
  assert.match(shortcuts, /\}, \[activeCwd, gitWorkspaceOpen,/);
  assert.match(workspace, /if \(event\.key !== "Escape" \|\| event\.defaultPrevented\) return;\s*event\.preventDefault\(\);\s*event\.stopPropagation\(\);\s*onClose\(\);/);
});

test("Git 工作区复用差异区并刷新侧栏", () => {
  assert.match(workspace, /refreshTarget=\{refreshTarget\}/);
  assert.match(panel, /refreshTarget && createPortal\([\s\S]*?t\("git\.refreshStatus"\)[\s\S]*?refreshTarget,/);
  assert.match(shell, /const refreshAfterGitChange = useCallback\(\(\) => \{\s*handleExplorerRefresh\(\);\s*setGitWorkspaceRefreshKey/);
});

test("进入 Git 工作区自动收起侧栏，返回聊天时重新展开", () => {
  assert.match(shell, /const toggleGitWorkspace = useCallback[\s\S]*?setGitWorkspace\(\{ cwd, contextCwd \}\);\s*setSidebarOpen\(false\);/);
  assert.match(shell, /const closeGitWorkspace = useCallback\(\(\) => guardGitDraft\(\(\) => \{\s*setGitWorkspace\(null\);\s*setSidebarOpen\(true\);/);
});

test("当前更改与历史文件都送到共用差异区，保留各自的比较基准", () => {
  assert.match(panel, /onSelectFile\(\{ scope: "unstaged", path: file\.filePath \}\)/);
  assert.match(panel, /onSelectFile\(\{ scope: "staged", path: file\.filePath \}\)/);
  assert.match(history, /onSelectFile\(\{ scope: "commit", hash: commit\.hash, path: file\.path, oldPath: file\.oldPath \}\)/);
  assert.match(workspace, /<WorkspaceDiff cwd=\{cwd\} selection=\{selection\}/);
  assert.doesNotMatch(history, /showModal\(|<dialog\b/);
});

test("冲突编辑器位于文件对比区域，浏览其他差异时不卸载草稿", () => {
  assert.match(workspace, /id=\{diffId\}[\s\S]*?ref=\{setConflictTarget\} hidden=\{!showingConflict\}/);
  assert.match(panel, /conflictTarget && conflict\?\.cwd === cwd && createPortal\([\s\S]*?<GitConflictEditor[\s\S]*?conflictTarget,/);
  assert.doesNotMatch(conflictEditor, /showModal\(|<dialog\b|document\.body/);
  assert.match(shell, /conflictEditorRef\.current\.requestLeave\(leave\)/);
});

test("右侧上下分隔条在短窗口中仍为两个区域保留空间", () => {
  assert.deepEqual(getGitWorkspaceSplitBounds(680), { min: 230, max: 540, initial: 356 });
  assert.deepEqual(getGitWorkspaceSplitBounds(360), { min: 183, max: 233, initial: 187 });
  assert.deepEqual(getGitWorkspaceSplitBounds(0), { min: 0, max: 0, initial: 0 });
  assert.match(workspace, /growthDirection: "down"/);
  assert.match(workspace, /sizing\.separatorProps[\s\S]*?aria-controls=\{diffId\}/);
});

test("Git 面板在远程区显示地址，分支同步数字仍由工作树选择框展示", () => {
  assert.doesNotMatch(panel, /git-panel-path|className="git-summary"/);
  assert.match(panel, /<GitRemoteControls[\s\S]*?names=\{summary\.remotes\} name=\{summary\.remoteName\} url=\{summary\.remote\}/);
  assert.match(remoteControls, /<select[\s\S]*?names\.map\(/);
  assert.match(remoteControls, /<code title=\{url \?\? undefined\}>/);
  assert.match(sidebar, /worktreeState\.forCwd === selectedCwd \? worktreeState\.branchSync : null/);
  const selector = sidebar.match(/<button\b[^>]*\baria-expanded=\{wtDropdownOpen\}[\s\S]*?<\/button>/)?.[0];
  assert.ok(selector);
  assert.match(selector, /branchSync &&[\s\S]*?branchSync\.ahead[\s\S]*?branchSync\.behind/);
  assert.match(sidebar, /\[selectedCwd, wtRefreshKey, refreshKey, gitWorkspaceRefreshKey\]/);
  assert.match(sidebar, /subscribeToWindowForeground\(\(\) => \{ void loadWorktrees\(true\); \}\)/);
});

test("Git 操作区自动重读只读本地状态，工具栏刷新仍同步远程", () => {
  assert.match(panel, /if \(!refreshRemote\) params\.set\("localOnly", "true"\)/);
  assert.match(panel, /if \(progressiveSignal\) params\.set\("progressive", "true"\)/);
  assert.match(panel, /void refresh\(false, undefined, controller\.signal\)\.catch[\s\S]*?return \(\) => controller\.abort\(\);\s*\}, \[refresh, historyMutation\]/);
  assert.match(panel, /generation === statusRequest\.current && !progressiveSignal\?\.aborted\) setSummary\(data\)/);
  assert.match(panel, /const refreshFromToolbar = async \(\) => \{[\s\S]*?const local = await refresh\(\);[\s\S]*?onChanged\(\);[\s\S]*?await refresh\(true\);/);
});

test("远程在 Git 操作区顶部，提交与提交并推送相邻，不再显示独立合并区", () => {
  const headings = [...panel.matchAll(/<SectionTitle title=\{[^\n]*?t\("(git\.\w+)"/g)].map((match) => match[1]);
  assert.deepEqual(headings, ["git.changes", "git.stagedSummary", "git.commit", "git.tags"]);
  assert.match(panel, /additions === null \|\| summary\.changes\.deletions === null \? t\("git\.changes"\) : t\("git\.changesSummary"/);
  assert.ok(panel.indexOf("<GitRemoteControls") < panel.indexOf('<SectionTitle title={summary.changes.additions'));
  assert.doesNotMatch(panel, /MergeBranchPicker|git\.mergeBranch/);
  assert.match(panel, /label=\{t\("git\.commit"\)\} action="commit"[^\n]*run\("commit", \{ message \}\)[^\n]*\n\s*<ActionButton label=\{t\("git\.commitAndPush"\)\} action="commit_and_push"[^\n]*run\("commit_and_push", \{ message \}\)/);
});

test("提交并推送先完成本地提交，普通推送和组合操作都只在确认后发起推送", () => {
  assert.match(panel, /const firstAction = action === "commit_and_push" \? "commit" : action;[\s\S]*?await request\(firstAction, extra\);[\s\S]*?setPushPrompt\(\{ cwd, committed: true, remoteName: data\.remoteName \}\)/);
  assert.match(panel, /action="push"[^\n]*setPushPrompt\(\{ cwd, committed: false, remoteName: summary\.remoteName \}\)/);
  assert.equal([...panel.matchAll(/run\("push"/g)].length, 1);
  assert.match(panel, /run\("push", \{ previewToken: preview\.token, remoteName: preview\.remote \}/);
  assert.match(pushDialog, /"push-preview", cwd, \{ remoteName \}/);
  assert.match(pushDialog, /"push-preview", cwd, \{ remoteName, token, offset:/);
  assert.match(panel, /onCancel=\{\(\) => setPushPrompt\(null\)\} onPush=\{confirmPush\}/);
});

test("推送预览的分支只读，提交选择驱动右侧文件和详情", async () => {
  const dialog = await read("components/GitPushDialog.tsx");
  assert.doesNotMatch(dialog, /<select\b|BranchPicker/);
  assert.match(dialog, /preview\.remote\}\/\{preview\.targetBranch/);
  assert.match(dialog, /onClick=\{\(\) => setHash\(item\.hash\)\}/);
  assert.match(dialog, /load<GitHistoryCommit>\("commit", cwd, \{ hash \}/);
  assert.match(dialog, /commit\.files\.map/);
  assert.match(dialog, /commit\.message/);
  assert.match(dialog, /await onPush\(preview\)/);
});

test("Git 操作区的拉取入口统一在没有已存 HTTPS 或 SSH 凭据时弹出确认框", () => {
  assert.equal([...panel.matchAll(/action="pull" busy=\{busy\}[^\n]*onClick=\{\(\) => requestPull\(\)\}/g)].length, 2);
  assert.match(panel, /if \(!hasSavedCredential && \(kind === "https" \|\| kind === "ssh"\)\) \{\s*setPullPrompt\(\{ cwd, remote, kind, rebase \}\);\s*return;\s*\}\s*pull\(rebase\);/);
});

test("取消凭据确认不拉取，确认保留原拉取模式，留空不会发送凭据", () => {
  assert.match(panel, /pullPrompt\.remote === summary\.remote && pullPrompt\.kind === summary\.credentialKind/);
  assert.match(panel, /onCancel=\{\(\) => setPullPrompt\(null\)\}/);
  assert.match(panel, /onConfirm=\{\(draft\) => \{ setPullPrompt\(null\); pull\(pullPrompt\.rebase, draft\); \}\}/);
  assert.match(panel, /run\("pull", \{ rebase \}, draft\)/);
  assert.match(panel, /const canUsePanelCredential = gitAction === "push_tag" \? summary\?\.remotePushMatchesFetch\s*: isRemoteAction\(gitAction\)/);
  assert.match(panel, /canUsePanelCredential && draft\?\.secret && draft\.secret !== SAVED_CREDENTIAL_MASK/);
  assert.match(panel, /const credentials = credential && draft \? \{\s*credential, rememberCredential: draft\.rememberCredential,/);
  assert.match(panel, /action: gitAction, remoteName: summary\?\.remoteName \?\? "", \.\.\.payload, \.\.\.credentials/);
  assert.match(panel, /onCancel=\{\(event\) => \{ event\.preventDefault\(\); onCancel\(\); \}\}/);
});

test("自动拉取恢复成功后说明备份仍在，失败时按阶段弹出恢复指引", () => {
  assert.match(panel, /action === "pull" && data\.pullBackup/);
  assert.match(panel, /reason instanceof ApiJsonError[\s\S]*?\.pullRecovery/);
  assert.match(panel, /setPullFailure\(\{ \.\.\.recovery, cwd, detail \}\)/);
  assert.match(panel, /pullRecoveryDialog\.current\?\.showModal\(\)/);
  assert.match(panel, /pullFailure\.stage === "restore" \? "git stash show --include-untracked -p" : "git stash apply --index"/);
  assert.match(panel, /openConflict\(pullConflictPath\)/);
});

test("两种提交先写本地，不使用远程凭据，提交成功后才清空说明或打开推送预览", () => {
  assert.match(panel, /const firstAction = action === "commit_and_push" \? "commit" : action/);
  assert.doesNotMatch(panel, /gitAction === "commit"|git\.checkingBeforeCommit/);
  assert.match(panel, /const data = await request\(firstAction, extra\);\s*if \(firstAction === "commit"\) setMessage\(""\);[\s\S]*?setSummary\(data\);\s*if \(action === "commit_and_push" && data\.remoteName\) setPushPrompt/);
  assert.match(panel, /const canCommit = [^\n]+conflictCount === 0 && !summary\?\.operation/);
});

test("确认推送会自动同步，出现冲突后只提供人工解决入口", async () => {
  const dialog = await read("components/GitPushDialog.tsx");
  assert.match(panel, /code === "push_merge_conflict"[\s\S]*?current\?\.mergeConflicts\?\.\[0\]/);
  assert.match(panel, /onResolveConflict=\{\(path\) => \{ setPushPrompt\(null\); if \(path\) openConflict\(path\);/);
  assert.match(dialog, /if \(!preview \|\| pushing/);
  assert.match(dialog, /gitPush.syncOnConfirm/);
  assert.match(dialog, /onResolveConflict\(conflict.path\)/);
});

test("侧边栏当前分支推送也使用预览令牌，自动合并冲突时可打开 Git 工作区", () => {
  const handler = sidebar.split("const handleBranchGitAction =")[1]?.split("const handleDeleteBranch =")[0] ?? "";
  assert.match(handler, /if \(action === "push"\)[\s\S]*?\/api\/git\/push-preview\?\$\{query\}[\s\S]*?body\.previewToken = preview\.token/);
  assert.match(handler, /action === "push_branch"\) \{\s*body\.branch = branch;/);
  assert.match(handler, /code === "push_merge_conflict"[\s\S]*?setPushBlocked/);
  assert.match(sidebar, /<SidebarPushBlockedDialog[\s\S]*?openRepositoryGitPanel\(pushBlocked\.cwd\)/);
});

test("侧栏和 Git 历史按完整引用删除分支，不连带移除工作树", async () => {
  const actions = await read("components/GitRefActions.tsx");
  assert.match(sidebar, /sidebar\.deleteLocalBranch[^\n]*[\s\S]*?reference: `refs\/heads\/\$\{branch\}`/);
  assert.match(sidebar, /sidebar\.deleteRemoteBranch[^\n]*[\s\S]*?reference: `refs\/remotes\/\$\{branch\}`/);
  const handler = sidebar.split("const handleDeleteBranch =")[1]?.split("const handleRemoveWorktree =")[0] ?? "";
  assert.match(handler, /requestGitRefAction\(target\.cwd, target\.reference,/);
  assert.doesNotMatch(handler, /\/api\/worktrees|delete_remote_branch|delete_branch/);
  assert.match(actions, /const canForceDelete = isDelete && kind === "local";/);
  assert.match(actions, /const \[forceDelete, setForceDelete\] = useState\(false\)/);
  assert.match(actions, /canForceDelete && forceDelete \? \{ action: "delete", force: true \} : \{ action: "delete" \}/);
});

function foregroundWindow() {
  const target = new EventTarget();
  target.document = Object.assign(new EventTarget(), { visibilityState: "visible" });
  const frames = new Map();
  let nextFrame = 0;
  target.requestAnimationFrame = (callback) => {
    frames.set(++nextFrame, callback);
    return nextFrame;
  };
  target.cancelAnimationFrame = (frame) => frames.delete(frame);
  target.paint = () => {
    for (const [frame, callback] of frames) {
      frames.delete(frame);
      callback();
    }
  };
  target.setVisibility = (visibilityState) => {
    target.document.visibilityState = visibilityState;
    target.document.dispatchEvent(new Event("visibilitychange"));
  };
  return target;
}

test("回到前台时合并可见性和焦点事件，窗口未隐藏时重新聚焦也会刷新", () => {
  const target = foregroundWindow();
  let refreshes = 0;
  const stop = subscribeToWindowForeground(() => refreshes++, target);

  target.setVisibility("hidden");
  target.dispatchEvent(new Event("focus"));
  target.paint();
  assert.equal(refreshes, 0);

  target.setVisibility("visible");
  target.dispatchEvent(new Event("focus"));
  target.paint();
  assert.equal(refreshes, 1);

  target.dispatchEvent(new Event("focus"));
  target.paint();
  assert.equal(refreshes, 2);
  stop();
});

test("刷新前再次隐藏或切换项目卸载订阅时，不再触发旧刷新", () => {
  const target = foregroundWindow();
  const stop = subscribeToWindowForeground(() => assert.fail("不应触发刷新"), target);

  target.dispatchEvent(new Event("focus"));
  target.setVisibility("hidden");
  target.paint();

  target.setVisibility("visible");
  stop();
  target.paint();
  target.dispatchEvent(new Event("focus"));
  target.setVisibility("visible");
  target.paint();
});

test("桌面主窗口的原生焦点事件不依赖 DOM 焦点、可见性或绘制", async () => {
  const target = foregroundWindow();
  target.__PI_WEB_DESKTOP__ = true;
  let refreshes = 0;
  let nativeFocus;
  let unlistened = 0;
  const stop = subscribeToWindowForeground(() => refreshes++, target, async (event, callback, options) => {
    assert.equal(event, "tauri://focus");
    assert.deepEqual(options.target, { kind: "Window", label: "main" });
    nativeFocus = callback;
    return () => { unlistened++; };
  });
  await Promise.resolve();
  target.setVisibility("hidden");
  nativeFocus();
  assert.equal(refreshes, 1);
  target.setVisibility("visible");
  target.dispatchEvent(new Event("focus"));
  target.paint();
  assert.equal(refreshes, 1);

  nativeFocus();
  assert.equal(refreshes, 2);
  stop();
  nativeFocus();
  assert.equal(refreshes, 2);
  assert.equal(unlistened, 1);
});

test("桌面原生监听失败时仍能通过网页事件刷新", async () => {
  const target = foregroundWindow();
  target.__PI_WEB_DESKTOP__ = true;
  let refreshes = 0;
  const stop = subscribeToWindowForeground(() => refreshes++, target, async () => {
    throw new Error("无法监听原生事件");
  });
  await Promise.resolve();
  target.dispatchEvent(new Event("focus"));
  target.paint();
  assert.equal(refreshes, 1);
  stop();
});

test("切换项目时清理尚未完成注册的原生监听", async () => {
  const target = foregroundWindow();
  target.__PI_WEB_DESKTOP__ = true;
  let unlistened = false;
  const stop = subscribeToWindowForeground(() => assert.fail("不应触发旧项目刷新"), target, async () => {
    return () => { unlistened = true; };
  });
  stop();
  await Promise.resolve();
  assert.equal(unlistened, true);
});
