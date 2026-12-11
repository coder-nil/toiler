"use client";

import { useCallback, useEffect, useId, useLayoutEffect, useMemo, useRef, useState, useSyncExternalStore, type RefObject } from "react";
import { ArrowLeft, GitBranch, GitCompareArrows, History, List, PanelLeft } from "lucide-react";
import { useGitResource } from "@/hooks/useGitResource";
import { useI18n } from "@/hooks/useI18n";
import { useResizablePanel } from "@/hooks/useResizablePanel";
import { useTheme } from "@/hooks/useTheme";
import { highlightDiffFile, type DiffSyntaxToken } from "@/lib/diff-syntax";
import { getFileName } from "@/lib/file-paths";
import { gitOperationEntries, subscribeGitOperations, type GitOperationEntry } from "@/lib/git-operation-log";
import { workspaceDiffUrl, type GitDiffSelection } from "@/lib/git-workspace";
import { CHAT_TOP_BAR_HEIGHT, getGitWorkspaceSplitBounds } from "@/lib/panel-layout";
import { parseUnifiedPatch, type SplitDiffCell, type SplitDiffFile } from "@/lib/patch";
import { darkSyntaxTheme, lightSyntaxTheme } from "@/lib/syntax-highlighter-theme";
import type { GitConflictEditorHandle } from "./GitConflictEditor";
import { GitHistoryPanel } from "./GitHistoryPanel";
import { GitPanel } from "./GitPanel";
import { WorkspaceDiffNavigation } from "./WorkspaceDiffNavigation";
import styles from "./GitWorkspace.module.css";

const LOWER_PANES = ["history", "log"] as const;
const PANES = ["changes", "diff", ...LOWER_PANES] as const;
type Pane = typeof PANES[number];
const EMPTY_LOG: readonly GitOperationEntry[] = [];

interface Props {
  cwd: string;
  sessionId: string | null;
  sidebarOpen: boolean;
  refreshKey: number;
  conflictEditorRef: RefObject<GitConflictEditorHandle | null>;
  onToggleSidebar: () => void;
  onClose: () => void;
  onChanged: () => void;
}

export function GitWorkspace({ cwd, sessionId, sidebarOpen, refreshKey, conflictEditorRef, onToggleSidebar, onClose, onChanged }: Props) {
  const { t, locale } = useI18n();
  const [selection, setSelection] = useState<GitDiffSelection | null>(null);
  const [pane, setPane] = useState<Pane>("changes");
  const [lowerPane, setLowerPane] = useState<typeof LOWER_PANES[number]>("history");
  const [historyTools, setHistoryTools] = useState<HTMLDivElement | null>(null);
  const entries = useSyncExternalStore(subscribeGitOperations, () => gitOperationEntries(cwd), () => EMPTY_LOG);
  const latestFailed = entries[0]?.status === "failure";
  const logTime = useMemo(() => new Intl.DateTimeFormat(locale, { dateStyle: "short", timeStyle: "medium" }), [locale]);
  const [refreshTarget, setRefreshTarget] = useState<HTMLDivElement | null>(null);
  const [historyMutation, setHistoryMutation] = useState(0);
  const [conflictTarget, setConflictTarget] = useState<HTMLDivElement | null>(null);
  const [showingConflict, setShowingConflict] = useState(false);
  const [regionHeight, setRegionHeight] = useState(0);
  const diffId = useId();
  const changesId = useId();
  const historyId = useId();
  const logId = useId();
  const paneIds = { changes: changesId, diff: diffId, history: historyId, log: logId };
  const body = useRef<HTMLDivElement>(null);
  const diffHeight = useRef(getGitWorkspaceSplitBounds(680).initial);
  const bounds = getGitWorkspaceSplitBounds(regionHeight || 680);
  const getMaxDiffHeight = useCallback(() => bounds.max, [bounds.max]);
  const getDefaultDiffHeight = useCallback(() => getGitWorkspaceSplitBounds(regionHeight || body.current?.clientHeight || 680).initial, [regionHeight]);
  const sizing = useResizablePanel({
    ariaLabel: t("gitWorkspace.resizeDiff"), cssVariable: "--git-workspace-diff-height",
    defaultWidth: bounds.initial, getDefaultWidth: getDefaultDiffHeight, getMaxWidth: getMaxDiffHeight, minWidth: bounds.min,
    maxWidth: bounds.max, growthDirection: "down", widthRef: diffHeight,
    storageKey: "toiler-git-workspace-diff-height",
  });
  const regions = sizing.panelRef;
  useLayoutEffect(() => {
    const element = regions.current;
    if (!element) return;
    const measure = () => setRegionHeight(element.clientHeight);
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [regions]);
  const back = useRef<HTMLButtonElement>(null);
  useEffect(() => { back.current?.focus({ preventScroll: true }); }, []);

  function selectPane(name: Pane) {
    setPane(name);
    if (name === "history" || name === "log") setLowerPane(name);
  }

  function paneLabel(name: Pane) {
    return <>{t(`gitWorkspace.${name}`)}{name === "log" && latestFailed && <>
      <span className={styles.logDot} aria-hidden="true" /><span className="sr-only"> · {t("gitLog.latestFailed")}</span>
    </>}</>;
  }

  function showConflict() {
    setShowingConflict(true);
    setPane("diff");
  }

  function selectFile(file: GitDiffSelection) {
    setShowingConflict(false);
    setSelection(file);
    setPane("diff");
    const tab = body.current?.querySelector<HTMLButtonElement>('[data-workspace-tab="diff"]');
    if (tab?.getClientRects().length) tab.focus({ preventScroll: true });
  }

  return <section className={styles.workspace} aria-label={t("gitWorkspace.title")} onKeyDown={(event) => {
    if (event.key !== "Escape" || event.defaultPrevented) return;
    event.preventDefault();
    event.stopPropagation();
    onClose();
  }}>
    <header className={`app-chrome app-topbar ${styles.topBar}`} data-sidebar-open={sidebarOpen ? "true" : "false"}
      data-tauri-drag-region="deep" style={{ height: `calc(${CHAT_TOP_BAR_HEIGHT}px + env(safe-area-inset-top))` }}>
      {!sidebarOpen && <button type="button" className="app-toolbar-btn" onClick={onToggleSidebar} aria-label={t("sidebar.show")} title={t("sidebar.show")}>
        <PanelLeft size={16} aria-hidden="true" />
      </button>}
      <GitBranch size={16} aria-hidden="true" />
      <h1>{t("gitWorkspace.title")}</h1>
      <span className={styles.repository} title={cwd}>{getFileName(cwd) || cwd}</span>
      <button ref={back} type="button" className={`app-toolbar-btn ${styles.back}`} onClick={onClose}>
        <ArrowLeft size={15} aria-hidden="true" />{t("gitWorkspace.back")}
      </button>
    </header>
    <div ref={body} className={styles.body} data-pane={pane}>
      <nav className={styles.navigation} aria-label={t("gitWorkspace.title")}>
        {PANES.map((name) => <button type="button" key={name} data-workspace-tab={name} aria-controls={paneIds[name]} aria-pressed={name === pane} onClick={() => selectPane(name)}>
          {paneLabel(name)}
        </button>)}
      </nav>
      <div ref={regions} className={styles.regions} data-resizing={sizing.isResizing || undefined}>
        <section id={changesId} className={styles.changes} aria-label={t("gitWorkspace.changes")}>
          <header className={styles.paneBar}><h2>{t("gitWorkspace.changes")}</h2><div ref={setRefreshTarget} /></header>
          <GitPanel cwd={cwd} sessionId={sessionId} refreshTarget={refreshTarget} refreshButtonClassName={styles.iconButton}
            historyMutation={historyMutation} onClose={onClose} onChanged={onChanged} onSelectFile={selectFile} selectedFile={selection}
            conflictTarget={conflictTarget} conflictActive={showingConflict} conflictEditorRef={conflictEditorRef}
            onShowConflict={showConflict} onHideConflict={() => setShowingConflict(false)} />
        </section>
        <div id={diffId} className={styles.diffRegion}>
          <div hidden={showingConflict} className={styles.diffView}><WorkspaceDiff cwd={cwd} selection={selection} refreshKey={refreshKey} /></div>
          {/* 隐藏而不卸载，返回冲突时 Monaco 保留草稿和撤销栈。 */}
          <div ref={setConflictTarget} hidden={!showingConflict} className={styles.diffView} />
        </div>
        <div {...sizing.separatorProps} className={styles.separator} aria-controls={diffId} title={t("gitWorkspace.resizeDiff")} />
        <div className={styles.lower} data-lower-pane={lowerPane}>
          <div className={styles.lowerBar}>
            <nav className={styles.lowerNavigation} aria-label={t("gitWorkspace.lowerNavigation")}>
              {LOWER_PANES.map((name) => {
                const Icon = name === "history" ? History : List;
                return <button type="button" key={name} aria-controls={paneIds[name]} aria-pressed={name === lowerPane} onClick={() => selectPane(name)}>
                  <Icon size={15} aria-hidden="true" />{paneLabel(name)}
                </button>;
              })}
            </nav>
            <div ref={setHistoryTools} className={styles.historyTools} hidden={lowerPane !== "history"} />
          </div>
          <div id={historyId} className={styles.history} hidden={lowerPane !== "history"}>
            <GitHistoryPanel cwd={cwd} refreshKey={refreshKey} onSelectFile={selectFile} selectedFile={selection} toolbarTarget={historyTools}
              onChanged={() => { setHistoryMutation((value) => value + 1); onChanged(); }} />
          </div>
          <section id={logId} className={styles.log} hidden={lowerPane !== "log"} tabIndex={0} aria-label={t("gitWorkspace.log")}>
            {entries.length === 0 ? <p className={styles.hint}>{t("gitLog.empty")}</p> : <ol className={styles.logList}>
              {entries.map((entry) => <li className={styles.logEntry} key={entry.id}>
                <div className={styles.logHeader}>
                  <time dateTime={new Date(entry.timestamp).toISOString()}>{logTime.format(entry.timestamp)}</time>
                  <strong>{t(entry.label)}</strong>
                  {entry.target && <code>{entry.target}</code>}
                  <span className={styles.logStatus} data-status={entry.status}>{t(`gitLog.${entry.status}`)}</span>
                </div>
                {entry.detail && <p>{entry.detail}</p>}
              </li>)}
            </ol>}
          </section>
        </div>
      </div>
    </div>
  </section>;
}

interface DiffResponse { patch: string; oversized: boolean }

function WorkspaceDiff({ cwd, selection, refreshKey }: { cwd: string; selection: GitDiffSelection | null; refreshKey: number }) {
  const { t } = useI18n();
  const url = selection ? workspaceDiffUrl(cwd, selection) : null;
  const { data, error, retry } = useGitResource<DiffResponse>(url, selection?.scope === "commit" ? 0 : refreshKey);
  const scroller = useRef<HTMLDivElement>(null);
  const table = useRef<HTMLTableElement>(null);
  const scrollId = useId();
  useLayoutEffect(() => { scroller.current?.scrollTo(0, 0); }, [url]);

  const patch = data?.patch;
  const files = useMemo(() => patch ? parseUnifiedPatch(patch) : null, [patch]);
  const navigable = selection !== null && selection.scope !== "commit";
  const [beforeLabel, afterLabel] = selection ? DIFF_SOURCES[selection.scope].map((source) => t(source)) : ["", ""];
  return <section className={styles.diff} aria-label={t("gitWorkspace.diff")}>
    <header className={styles.paneBar}>
      <GitCompareArrows size={15} aria-hidden="true" />
      <h2>{t("gitWorkspace.diff")}</h2>
      {selection && <>
        <span className={styles.fileName} title={selection.path}>{selection.scope === "commit" ? selection.path : getFileName(selection.path)}</span>
        <span className={styles.scope} title={selection.scope === "commit" ? selection.hash : undefined}>
          {selection.scope === "commit" ? selection.hash.slice(0, 8) : t(`gitWorkspace.${selection.scope}`)}
        </span>
      </>}
    </header>
    <div className={styles.diffBody}>
      <div id={scrollId} ref={scroller} className={styles.diffScroll} tabIndex={0} role="region" aria-label={t("gitWorkspace.diff")}>
        {!selection ? <p className={styles.hint}>{t("gitWorkspace.pickFile")}</p> :
          !data ? !error && <p className={styles.hint} role="status">{t("gitHistory.loading")}</p> :
            data.oversized ? <p className={styles.hint}>{t("gitWorkspace.oversized")}</p> :
              !patch ? <p className={styles.hint}>{t("gitWorkspace.noTextDiff")}</p> :
                files ? <WorkspacePatch files={files} path={selection.path} beforeLabel={beforeLabel} afterLabel={afterLabel}
                  navigable={navigable} table={table} /> : <pre className={styles.patchMeta}>{patch}</pre>}
        {error && <div className={styles.hint} role="alert">
          <p>{error}</p><button type="button" className={styles.retry} onClick={retry}>{t("gitHistory.retry")}</button>
        </div>}
      </div>
      {files && !data?.oversized && navigable &&
        <WorkspaceDiffNavigation key={url} patchText={patch} scroller={scroller} table={table} controls={scrollId} beforeLabel={beforeLabel} afterLabel={afterLabel} />}
    </div>
  </section>;
}

const DIFF_SOURCES = {
  unstaged: ["gitWorkspace.staged", "gitWorkspace.unstaged"],
  staged: ["gitWorkspace.diffHead", "gitWorkspace.staged"],
  commit: ["gitWorkspace.diffParent", "gitWorkspace.diffCommit"],
} as const;

function WorkspacePatch({ files, path, beforeLabel, afterLabel, navigable, table }: {
  files: SplitDiffFile[]; path: string; beforeLabel: string; afterLabel: string; navigable: boolean; table: RefObject<HTMLTableElement | null>;
}) {
  const { t } = useI18n();
  const { theme } = useTheme();
  const colors = theme === "dark" ? darkSyntaxTheme : lightSyntaxTheme;
  const syntax = useMemo(() => files.map((file) => highlightDiffFile(file, path)), [files, path]);
  const noNewlineLabel = t("gitWorkspace.diffNoNewline");
  const gutter = navigable && <td aria-hidden="true" />;
  return <table ref={table} className={styles.splitPatch}>
    {navigable && <colgroup><col /><col className={styles.diffNavigationColumn} /><col /></colgroup>}
    <thead><tr>
      <th scope="col">{beforeLabel}</th>
      {navigable && <th className={styles.diffNavigationHeader} aria-hidden="true" />}
      <th scope="col">{afterLabel}</th>
    </tr></thead>
    {files.map((file, index) => <tbody key={index}>
      {files.length > 1 && <tr className={styles.filePaths}>
        <td>{file.oldPath}</td>{gutter}<td>{file.newPath}</td>
      </tr>}
      {file.rows.map((row, rowIndex) => row.type === "hunk" ? (
        <tr key={rowIndex}>
          <td colSpan={navigable ? undefined : 2} className={styles.patchHunk}>{row.text}</td>
          {navigable && <td colSpan={2} className={styles.patchHunk} aria-hidden="true" />}
        </tr>
      ) : <tr key={rowIndex} data-diff-line={navigable || undefined}
        data-old-line={navigable ? row.left.lineNo ?? undefined : undefined}
        data-new-line={navigable ? row.right.lineNo ?? undefined : undefined}>
        <PatchCell cell={row.left} tokens={syntax[index].get(row.left)} colors={colors} noNewlineLabel={noNewlineLabel} />
        {gutter}
        <PatchCell cell={row.right} tokens={syntax[index].get(row.right)} colors={colors} noNewlineLabel={noNewlineLabel} />
      </tr>)}
    </tbody>)}
  </table>;
}

function PatchCell({ cell, tokens, colors, noNewlineLabel }: {
  cell: SplitDiffCell; tokens?: DiffSyntaxToken[]; colors: typeof lightSyntaxTheme; noNewlineLabel: string;
}) {
  const marker = cell.type === "removed" ? "−" : cell.type === "added" ? "+" : "";
  return <td className={styles.patchCell} data-type={cell.type}>
    {cell.type !== "empty" && <div className={styles.patchLine}>
      <span className={styles.lineNumber}>{cell.lineNo}</span>
      <span className={styles.lineMarker}>{marker}</span>
      <span className={styles.lineText}>
        {tokens?.map(({ text, classes }, index) => {
          // 只取前景色，避免主题样式覆盖差异底色或改变两侧行高。
          for (let i = classes.length - 1; i >= 0; i--) {
            const color = colors[classes[i]]?.color;
            if (color) return <span key={index} style={{ color }}>{text}</span>;
          }
          return text;
        }) ?? cell.text}
        {cell.noNewline && <span className={styles.noNewline}>{noNewlineLabel}</span>}
      </span>
    </div>}
  </td>;
}
