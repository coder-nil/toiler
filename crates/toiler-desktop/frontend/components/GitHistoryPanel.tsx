"use client";

import { useCallback, useEffect, useId, useMemo, useRef, useState, type CSSProperties } from "react";
import { ChevronRight, FileText, GitBranch, GitCommitHorizontal, GitMerge, MoreHorizontal, RefreshCw, Search, Star, Tag } from "lucide-react";
import { createPortal } from "react-dom";
import { gitOperationError, recordGitOperation } from "@/lib/git-operation-log";
import type { GitDiffSelection } from "@/lib/git-workspace";
import { useGitResource, requestGitResource } from "@/hooks/useGitResource";
import { useI18n } from "@/hooks/useI18n";
import { useResizablePanel } from "@/hooks/useResizablePanel";
import { readApiJson } from "@/lib/api-json";
import { GIT_HISTORY_REFS_DEFAULT_WIDTH, GIT_HISTORY_REFS_MAX_WIDTH, GIT_HISTORY_REFS_MIN_WIDTH, getGitHistoryRefsDefaultWidth, getGitHistoryRefsMaxWidth } from "@/lib/panel-layout";
import { favoritesFirst, historyFilterParams, layoutGitHistory, shortRef, type GitHistoryCriteria, type GitHistoryBranch, type GitHistoryCommit, type GitHistoryPage, type GitHistoryRef, type GitHistoryRefs } from "@/lib/git-history";
import { CommitActionMenu, CommitResetDialog, type CommitActionAnchor, type CommitActionTarget, type GitResetMode } from "./GitHistoryActions";
import { GitRefActions, type RefActionAnchor } from "./GitRefActions";
import styles from "./GitHistoryPanel.module.css";

type Pane = "refs" | "commits" | "details";
const PANES = ["refs", "commits", "details"] as const;
const EMPTY_CRITERIA: GitHistoryCriteria = { commitId: "", subject: "", author: "", fromDate: "", toDate: "" };
const REF_GROUPS = [
  ["refs/heads/", "sidebar.localBranches", GitBranch],
  ["refs/remotes/", "sidebar.remoteBranches", GitBranch],
  ["refs/tags/", "git.tags", Tag],
] as const;

function url(endpoint: string, cwd: string, params: Record<string, string> = {}) {
  return `/api/git/${endpoint}?${new URLSearchParams({ cwd, ...params })}`;
}

function errorMessage(error: unknown) {
  return error instanceof Error ? error.message : String(error);
}

function LoadState({ error, retry }: { error?: string; retry: () => void }) {
  const { t } = useI18n();
  if (!error) return <><span className="sr-only" role="status">{t("gitHistory.loading")}</span><SkeletonRows /></>;
  return <div className={styles.hint} role="alert">
    <strong>{t("gitHistory.loadError")}</strong>
    <p>{error}</p>
    <button className={styles.secondaryButton} type="button" onClick={retry}>{t("gitHistory.retry")}</button>
  </div>;
}

/**
 * 加载中的行骨架。三处资源(分支列表、提交记录、提交详情文件)共用:
 * 数据到达后都是同高的一列行,先占出这些行的位置,列表就不会从上往下“长”出来。
 * 加载文案由调用方挂在 `sr-only` 的 `role="status"` 上,骨架自己不读屏。
 */
function SkeletonRows({ rows = 6 }: { rows?: number }) {
  return <div className={styles.skeleton} aria-hidden="true">
    {Array.from({ length: rows }, (_, row) => <div key={row} className={styles.skeletonRow}>
      <span className={styles.skeletonBar} style={{ width: `${72 - (row % 3) * 13}%` }} />
    </div>)}
  </div>;
}

export function GitHistoryPanel({ cwd, refreshKey, onSelectFile, selectedFile, onChanged, toolbarTarget }: { cwd: string; refreshKey: number; onSelectFile: (file: GitDiffSelection) => void; selectedFile: GitDiffSelection | null; onChanged: () => void; toolbarTarget: HTMLElement | null }) {
  const { t } = useI18n();
  const panel = useRef<HTMLElement>(null);
  const refsId = useId();
  const refsWidth = useRef(GIT_HISTORY_REFS_DEFAULT_WIDTH);
  const [panelWidth, setPanelWidth] = useState(0);
  const getDefaultRefsWidth = useCallback(
    () => getGitHistoryRefsDefaultWidth(panelWidth || panel.current?.clientWidth || 0),
    [panelWidth],
  );
  const getMaxRefsWidth = useCallback(
    () => getGitHistoryRefsMaxWidth(panelWidth || panel.current?.clientWidth || 0),
    [panelWidth],
  );
  const refsResizer = useResizablePanel({
    ariaLabel: t("gitHistory.resizeRefs"),
    cssVariable: "--git-history-refs-width",
    defaultWidth: GIT_HISTORY_REFS_DEFAULT_WIDTH,
    getDefaultWidth: getDefaultRefsWidth,
    getMaxWidth: getMaxRefsWidth,
    growthDirection: "right",
    maxWidth: GIT_HISTORY_REFS_MAX_WIDTH,
    minWidth: GIT_HISTORY_REFS_MIN_WIDTH,
    storageKey: "toiler-git-history-refs-width",
    widthRef: refsWidth,
  });
  useEffect(() => {
    const element = panel.current;
    if (!element) return;
    // 打开主侧栏也会改变历史区宽度，此时窗口本身不会触发 resize。
    const observer = new ResizeObserver(([entry]) => setPanelWidth(entry.contentRect.width));
    observer.observe(element);
    return () => observer.disconnect();
  }, []);
  const searchButton = useRef<HTMLButtonElement>(null);
  const formId = useId();
  const [showFilters, setShowFilters] = useState(false);
  const [draft, setDraft] = useState<GitHistoryCriteria>(EMPTY_CRITERIA);
  const [criteria, setCriteria] = useState<GitHistoryCriteria>(EMPTY_CRITERIA);
  const params = useMemo(() => historyFilterParams(criteria), [criteria]);
  const searchKey = JSON.stringify(params);
  const filtered = searchKey !== "{}";
  const [pane, setPane] = useState<Pane>("commits");
  const [reference, setReference] = useState("HEAD");
  const [filter, setFilter] = useState("");
  const [reload, setReload] = useState(0);
  const [menu, setMenu] = useState<CommitActionAnchor | null>(null);
  const [refMenu, setRefMenu] = useState<(RefActionAnchor & { group: string }) | null>(null);
  const [resetTarget, setResetTarget] = useState<CommitActionTarget | null>(null);
  const actionTrigger = useRef<HTMLButtonElement | null>(null);
  const actionPending = useRef(false);
  const [actionBusy, setActionBusy] = useState(false);
  const [actionError, setActionError] = useState<string | null>(null);
  const version = `${refreshKey}:${reload}`;
  const resource = useGitResource<GitHistoryRefs>(url("refs", cwd), version);
  const { data } = resource;
  const [favoriteUpdate, setFavoriteUpdate] = useState<{ base: GitHistoryRefs; names: ReadonlySet<string> }>();
  const [favoritePending, setFavoritePending] = useState(false);
  const [favoriteError, setFavoriteError] = useState(false);
  const favorites = favoriteUpdate && favoriteUpdate.base === data ? favoriteUpdate.names : new Set(data?.favoriteBranches);

  async function toggleFavorite(name: string) {
    if (!data || favoritePending) return;
    const favorite = !favorites.has(name);
    setFavoritePending(true);
    setFavoriteError(false);
    try {
      await readApiJson<{ ok: true }>(await fetch("/api/git/branch-favorite", {
        method: "PUT",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ cwd, ref: name, favorite }),
      }));
      const names = new Set(favorites);
      if (favorite) names.add(name);
      else names.delete(name);
      setFavoriteUpdate({ base: data, names });
    } catch {
      setFavoriteError(true);
    } finally {
      setFavoritePending(false);
    }
  }

  const selectedRef = data?.refs.some((item) => item.name === reference) ? reference : "HEAD";
  const checkedOut = data?.refs.find((item) => item.name === data.headBranch);
  const canWrite = Boolean(checkedOut?.commit);

  const restoreActionFocus = useCallback(() => {
    const trigger = actionTrigger.current;
    (trigger?.isConnected ? trigger : searchButton.current)?.focus({ preventScroll: true });
  }, []);

  const closeMenu = useCallback((restoreFocus: boolean) => {
    setMenu(null);
    if (restoreFocus) restoreActionFocus();
  }, [restoreActionFocus]);

  const closeRefMenu = useCallback((restoreFocus: boolean) => {
    setRefMenu(null);
    if (restoreFocus) restoreActionFocus();
  }, [restoreActionFocus]);

  function openRefMenu(anchor: RefActionAnchor & { group: string }) {
    if (actionPending.current) return;
    actionTrigger.current = anchor.trigger;
    setMenu(null);
    setRefMenu(anchor);
  }

  function openMenu(anchor: CommitActionAnchor) {
    if (actionPending.current) return;
    setRefMenu(null);
    actionTrigger.current = anchor.trigger;
    setActionError(null);
    setMenu(anchor);
  }

  function menuTarget(): CommitActionTarget | null {
    if (!menu || !checkedOut?.commit) return null;
    return { commit: menu.commit, branch: checkedOut.name, head: checkedOut.commit };
  }

  async function runAction(target: CommitActionTarget, mode?: GitResetMode) {
    if (actionPending.current) return;
    actionPending.current = true;
    setActionBusy(true);
    setActionError(null);
    const operation = { label: mode ? "gitHistory.reset" : "gitHistory.cherryPick", target: target.commit.hash.slice(0, 8) };
    try {
      const response = await fetch("/api/git/history-action", {
        method: "POST",
        headers: { "Content-Type": "application/json" },
        body: JSON.stringify({ cwd, hash: target.commit.hash, expectedBranch: target.branch, expectedHead: target.head,
          ...(mode ? { action: "reset", mode } : { action: "cherry_pick" }) }),
      });
      await readApiJson<{ ok: true }>(response);
      recordGitOperation(cwd, { ...operation, status: "success" });
      setResetTarget(null);
    } catch (error) {
      recordGitOperation(cwd, { ...operation, status: "failure", detail: gitOperationError(error) });
      if (mode) setActionError(errorMessage(error));
    } finally {
      actionPending.current = false;
      setActionBusy(false);
      // 优选失败也可能留下待处理冲突，必须同步 Git 操作区和工作树状态。
      onChanged();
      requestAnimationFrame(() => {
        if (!panel.current?.isConnected || panel.current.ownerDocument.querySelector("dialog[open]")) return;
        restoreActionFocus();
      });
    }
  }

  function showPane(next: Pane) {
    setPane(next);
    const tab = panel.current?.querySelector<HTMLButtonElement>(`[data-navigation="${next}"]`);
    if (tab?.getClientRects().length) tab.focus({ preventScroll: true });
  }

  const query = filter.trim().toLowerCase();
  const visibleRefs = data?.refs.filter((item) => shortRef(item.name).toLowerCase().includes(query));
  const visibleRefsByName = new Map(visibleRefs?.map((item) => [item.name, item]));
  const recentBranches = (data?.recentBranches ?? []).flatMap((name) => {
    const item = visibleRefsByName.get(name);
    return item ? [item] : [];
  });
  const refGroups = [
    ...(recentBranches.length ? [{ key: "recent", label: "gitHistory.recentBranches", Icon: GitBranch, branches: true, items: recentBranches }] : []),
    ...REF_GROUPS.map(([prefix, label, Icon]) => {
      const branches = prefix !== "refs/tags/";
      const matches = visibleRefs?.filter((item) => item.name.startsWith(prefix)) ?? [];
      return { key: prefix, label, Icon, branches, items: branches ? favoritesFirst(matches, favorites) : matches };
    }),
  ];
  function selectRef(value: string) {
    setReference(value);
    showPane("commits");
  }

  function updateFilter(field: keyof GitHistoryCriteria, value: string) {
    setDraft((previous) => ({ ...previous, [field]: value }));
  }

  function applySearch(next: GitHistoryCriteria) {
    setCriteria(next);
    setShowFilters(false);
    showPane("commits");
    searchButton.current?.focus({ preventScroll: true });
  }

  return (
    <section ref={panel} className={styles.panel} aria-label={t("gitHistory.title")} data-pane={pane}>
      {toolbarTarget && createPortal(<>
        <button ref={searchButton} type="button" className={styles.queryButton} data-active={filtered}
          aria-expanded={showFilters} aria-controls={formId} onClick={() => setShowFilters((value) => !value)}>
          <Search size={14} aria-hidden="true" />{t(filtered ? "gitHistory.filtersActive" : "gitHistory.search")}
        </button>
        <button type="button" className={styles.iconButton} onClick={() => setReload((value) => value + 1)}
          aria-label={t("gitHistory.refresh")} title={t("gitHistory.refresh")}><RefreshCw size={15} aria-hidden="true" /></button>
      </>, toolbarTarget)}
      <GitRefActions cwd={cwd} data={data} anchor={refMenu} onClose={closeRefMenu} onChanged={onChanged} restoreFocus={restoreActionFocus}
        onSelection={(ref, next) => setReference((value) => next === "HEAD" || value === ref ? next : value)} />
      {!resetTarget && actionBusy && <span className="sr-only" role="status">{t("gitHistory.cherryPickBusy")}</span>}
      <form id={formId} hidden={!showFilters} className={styles.queryForm} aria-label={t("gitHistory.search")}
        onSubmit={(event) => { event.preventDefault(); applySearch(draft); }}>
        <label>{t("gitHistory.shortHash")}
          <input type="text" autoComplete="off" spellCheck={false} maxLength={8} pattern="[0-9A-Fa-f]{8}" value={draft.commitId}
            onChange={(event) => updateFilter("commitId", event.target.value)} />
        </label>
        <label>{t("gitHistory.subject")}
          <input type="search" value={draft.subject} onChange={(event) => updateFilter("subject", event.target.value)} />
        </label>
        <label>{t("gitHistory.author")}
          <input type="search" value={draft.author} onChange={(event) => updateFilter("author", event.target.value)} />
        </label>
        <label>{t("gitHistory.fromDate")}
          <input type="date" value={draft.fromDate} max={draft.toDate || undefined} onChange={(event) => updateFilter("fromDate", event.target.value)} />
        </label>
        <label>{t("gitHistory.toDate")}
          <input type="date" value={draft.toDate} min={draft.fromDate || undefined} onChange={(event) => updateFilter("toDate", event.target.value)} />
        </label>
        <div className={styles.queryActions}>
          <button type="button" className={styles.secondaryButton} onClick={() => { setDraft(EMPTY_CRITERIA); applySearch(EMPTY_CRITERIA); }}>
            {t("gitHistory.clearSearch")}
          </button>
          <button type="submit" className={`${styles.secondaryButton} ${styles.querySubmit}`}>{t("gitHistory.search")}</button>
        </div>
      </form>
      <nav className={styles.navigation} aria-label={t("gitHistory.title")}>
        {PANES.map((name) => <button type="button" key={name} data-navigation={name} aria-pressed={name === pane} onClick={() => showPane(name)}>
          {t(`gitHistory.${name}`)}
        </button>)}
      </nav>
      {data && resource.error && <LoadState error={resource.error} retry={resource.retry} />}
      <div ref={refsResizer.panelRef} className={styles.columns}>
        {!data && !resource.error && <>
          {/* 首屏就把三栏骨架立起来:分支栏、提交列表、提交详情各就各位,数据到达后
              只换内容,不再从一行「正在加载...」直接撑成三栏布局。 */}
          <span className="sr-only" role="status">{t("gitHistory.loading")}</span>
          <section className={`${styles.column} ${styles.refs}`} aria-hidden="true"><SkeletonRows rows={7} /></section>
          <div className={styles.refsDivider} aria-hidden="true" />
          <section className={`${styles.column} ${styles.commits}`} aria-hidden="true"><SkeletonRows rows={9} /></section>
          <section className={`${styles.column} ${styles.details}`} aria-hidden="true"><SkeletonRows rows={4} /></section>
        </>}
        {!data && resource.error && <div className={styles.loadError}><LoadState error={resource.error} retry={resource.retry} /></div>}
        {data && <>
          <section id={refsId} className={`${styles.column} ${styles.refs}`} aria-label={t("gitHistory.refs")}>
            <div className={styles.refToolbar}>
              <label className={styles.search}>
                <Search size={14} aria-hidden="true" />
                <input type="search" value={filter} onChange={(event) => setFilter(event.target.value)}
                  placeholder={t("gitHistory.filter")} aria-label={t("gitHistory.filter")} />
              </label>
            </div>
            <div className={styles.refScroll}>
              <button type="button" className={styles.refRow} aria-pressed={selectedRef === "HEAD"} onClick={() => selectRef("HEAD")}>
                <GitCommitHorizontal size={15} aria-hidden="true" />
                <span className={styles.ellipsis}>HEAD</span>
                <span className={`${styles.refSuffix} ${styles.ellipsis}`} title={data.headBranch ? shortRef(data.headBranch) : undefined}>
                  {data.headBranch ? shortRef(data.headBranch) : t("git.detachedHead")}
                </span>
              </button>
              {favoriteError && <p className={styles.hint} role="alert">{t("gitRefs.favoriteError")}</p>}
              {query && visibleRefs?.length === 0 && <p className={styles.hint}>{t("gitHistory.noMatches")}</p>}
              {refGroups.map(({ key, label, Icon, branches, items }) => {
                if (query && items.length === 0) return null;
                const activeRef = refMenu?.group === key ? refMenu.item.name : undefined;
                return <details className={styles.refGroup} open key={key}>
                  <summary><ChevronRight size={13} aria-hidden="true" />{t(label)}<span>{items.length}</span></summary>
                  {items.map((item) => <div key={item.name} className={styles.refItem} data-active={activeRef === item.name}>
                    <button type="button" className={styles.refRow} aria-pressed={selectedRef === item.name}
                      onClick={() => selectRef(item.name)} title={item.name} aria-haspopup="menu"
                      onContextMenu={(event) => {
                        event.preventDefault();
                        openRefMenu({ item, group: key, trigger: event.currentTarget, x: event.clientX, y: event.clientY });
                      }}
                      onKeyDown={(event) => {
                        if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
                        event.preventDefault();
                        const { left, bottom } = event.currentTarget.getBoundingClientRect();
                        openRefMenu({ item, group: key, trigger: event.currentTarget, x: left, y: bottom });
                      }}>
                      <Icon size={14} aria-hidden="true" />
                      <span className={styles.ellipsis}>{shortRef(item.name)}</span>
                      {item.name === data.headBranch && <span className={styles.current}>HEAD</span>}
                    </button>
                    {branches && <button type="button" className={styles.refFavorite} aria-pressed={favorites.has(item.name)}
                      aria-disabled={favoritePending || undefined}
                      aria-label={t("gitRefs.favorite", { branch: shortRef(item.name) })}
                      title={t(favorites.has(item.name) ? "gitRefs.unfavorite" : "gitRefs.favorite", { branch: shortRef(item.name) })}
                      onClick={() => void toggleFavorite(item.name)}>
                      <Star size={14} aria-hidden="true" />
                    </button>}
                    <button type="button" className={styles.refMore} aria-haspopup="menu" aria-expanded={activeRef === item.name}
                      aria-label={t("gitRefs.actions", { branch: shortRef(item.name) })} onClick={(event) => {
                        const { left, bottom } = event.currentTarget.getBoundingClientRect();
                        openRefMenu({ item, group: key, trigger: event.currentTarget, x: left, y: bottom });
                      }}>
                      <MoreHorizontal size={14} aria-hidden="true" />
                    </button>
                  </div>)}
                </details>;
              })}
            </div>
          </section>
          <div {...refsResizer.separatorProps} aria-controls={refsId} className={styles.refsDivider}
            data-resizing={refsResizer.isResizing} title={t("layout.resizeHint")} />
          <CommitHistory key={`${cwd}:${selectedRef}:${searchKey}`} cwd={cwd} reference={selectedRef} params={params} filtered={filtered} refs={data.refs} version={version} onOpenDetails={() => showPane("details")} onSelectFile={onSelectFile} selectedFile={selectedFile} onCommitMenu={openMenu} />
        </>}
      </div>
      {menu && <CommitActionMenu anchor={menu} canWrite={canWrite} onClose={closeMenu}
        onCherryPick={() => { const target = menuTarget(); closeMenu(true); if (target) void runAction(target); }}
        onReset={() => { const target = menuTarget(); closeMenu(false); if (target) setResetTarget(target); }} />}
      {resetTarget && <CommitResetDialog target={resetTarget} busy={actionBusy} error={actionError}
        onCancel={() => { setResetTarget(null); setActionError(null); requestAnimationFrame(restoreActionFocus); }}
        onConfirm={(mode) => void runAction(resetTarget, mode)} />}
    </section>
  );
}

type Continuation = { start: string; pages: GitHistoryPage[]; busy: boolean; error?: string };

function CommitHistory({ cwd, reference, params, filtered, refs, version, onOpenDetails, onSelectFile, selectedFile, onCommitMenu }: { cwd: string; reference: string; params: Record<string, string>; filtered: boolean; refs: GitHistoryRef[]; version: string; onOpenDetails: () => void; onSelectFile: (file: GitDiffSelection) => void; selectedFile: GitDiffSelection | null; onCommitMenu: (anchor: CommitActionAnchor) => void }) {
  const { locale, t } = useI18n();
  const initial = useGitResource<GitHistoryPage>(url("history", cwd, { ref: reference, ...params }), version);
  const start = initial.data?.start;
  const [pages, setPages] = useState<Continuation>();
  const [selection, setSelection] = useState<string | null>(null);
  const continuation = useRef<AbortController | null>(null);
  useEffect(() => () => {
    continuation.current?.abort();
    continuation.current = null;
  }, [start]);

  // 起始提交没变，已加载的续页仍然有效；分支移动后不能混用旧快照的分页偏移。
  if (pages && pages.start !== start) setPages(undefined);
  const loaded = pages?.start === start ? pages : undefined;
  const commits = useMemo(() => initial.data ? [initial.data, ...(loaded?.pages ?? [])].flatMap((page) => page.commits) : [], [initial.data, loaded?.pages]);
  // 筛选会跳过祖先，不能把相邻结果误画成连续的提交图。
  const graph = useMemo(() => filtered ? null : layoutGitHistory(commits), [filtered, commits]);
  const decorations = useMemo(() => {
    const byCommit = new Map<string, GitHistoryRef[]>();
    for (const item of refs) {
      if (!item.commit) continue;
      const current = byCommit.get(item.commit) ?? [];
      current.push(item);
      byCommit.set(item.commit, current);
    }
    return byCommit;
  }, [refs]);
  const selectedHash = selection && commits.some((commit) => commit.hash === selection) ? selection : commits[0]?.hash;
  const next = (loaded?.pages.at(-1) ?? initial.data)?.nextOffset;
  const date = useMemo(() => new Intl.DateTimeFormat(locale, { month: "short", day: "numeric", hour: "2-digit", minute: "2-digit" }), [locale]);
  const grid = { "--graph-width": `${graph ? graph.width * 13 + 11 : 0}px` } as CSSProperties;

  async function loadMore() {
    if (!start || next == null || continuation.current) return;
    const controller = new AbortController();
    continuation.current = controller;
    const previous = loaded?.pages ?? [];
    setPages({ start, pages: previous, busy: true });
    try {
      const page = await requestGitResource<GitHistoryPage>(url("history", cwd, { start, offset: String(next), ...params }), controller.signal);
      if (!controller.signal.aborted) setPages({ start, pages: [...previous, page], busy: false });
    } catch (error) {
      if (!controller.signal.aborted) setPages({ start, pages: previous, busy: false, error: errorMessage(error) });
    } finally {
      if (continuation.current === controller) continuation.current = null;
    }
  }

  return <>
    <section className={`${styles.column} ${styles.commits}`} aria-label={t("gitHistory.commits")} style={grid} data-filtered={filtered}>
      <div className={styles.columnBar}>
        <h3>{t("gitHistory.commits")}</h3>
        <span className={`${styles.scope} ${styles.ellipsis}`} title={reference}>{shortRef(reference)}</span>
      </div>
      <div className={styles.scroll}>
        <div className={`${styles.commitGrid} ${styles.commitHead}`} aria-hidden="true">
          {graph && <span />}<span>{t("gitHistory.hash")}</span><span>{t("gitHistory.subject")}</span><span>{t("gitHistory.author")}</span><span>{t("gitHistory.time")}</span>
        </div>
        {(!initial.data || initial.error) && <LoadState error={initial.error} retry={initial.retry} />}
        {initial.data && commits.length === 0 && <p className={styles.hint} role="status">{t(filtered ? "gitHistory.noSearchResults" : "gitHistory.noCommits")}</p>}
        <ul className={styles.list}>
          {commits.map((commit, index) => {
            const merge = commit.parents.length > 1;
            const labels = decorations.get(commit.hash);
            const labelTitle = labels?.map((item) => shortRef(item.name)).join(", ");
            return <li key={commit.hash}>
              <button type="button" className={styles.commitGrid} data-merge={merge || undefined} aria-pressed={selectedHash === commit.hash} aria-haspopup="menu"
                onContextMenu={(event) => {
                  event.preventDefault();
                  onCommitMenu({ commit, trigger: event.currentTarget, x: event.clientX, y: event.clientY });
                }}
                onKeyDown={(event) => {
                  if (event.key !== "ContextMenu" && !(event.shiftKey && event.key === "F10")) return;
                  event.preventDefault();
                  const { left, bottom } = event.currentTarget.getBoundingClientRect();
                  onCommitMenu({ commit, trigger: event.currentTarget, x: left, y: bottom });
                }} onClick={() => {
                  setSelection(commit.hash);
                  onOpenDetails();
                }}>
                {graph && <CommitGraph row={graph.rows[index]} width={graph.width} merge={merge} />}
                <code className={styles.commitShortId} title={commit.hash}>{commit.hash.slice(0, 8)}</code>
                <span className={styles.subject}>
                  <span className={styles.ellipsis} title={`${commit.subject} (${commit.hash.slice(0, 8)})`}>{commit.subject || t("gitHistory.noSubject")}</span>
                  {labels && <span className={styles.decoration} title={labelTitle}>
                    {labels[0].name.startsWith("refs/tags/") ? <Tag size={11} aria-hidden="true" /> : <GitBranch size={11} aria-hidden="true" />}
                    <span className={styles.ellipsis}>{shortRef(labels[0].name)}</span>
                    {labels.length > 1 && <span>+{labels.length - 1}</span>}
                  </span>}
                </span>
                <span className={`${styles.ellipsis} ${styles.author}`} data-own={commit.isOwnAuthor || undefined} title={commit.author}>{commit.author}</span>
                <time className={styles.time} dateTime={commit.authoredAt} title={commit.authoredAt}>{formatDate(date, commit.authoredAt)}</time>
              </button>
            </li>;
          })}
        </ul>
        {loaded?.error && <p className={styles.hint} role="alert">{loaded.error}</p>}
        {next != null && <div className={styles.pageControls}>
          <button type="button" className={styles.secondaryButton} disabled={loaded?.busy} onClick={() => void loadMore()}>
            {t(loaded?.busy ? "gitHistory.loading" : loaded?.error ? "gitHistory.retry" : "gitHistory.loadMore")}
          </button>
        </div>}
      </div>
    </section>
    <CommitDetails key={selectedHash ?? "empty"} cwd={cwd} hash={selectedHash} version={version} onSelectFile={onSelectFile} selectedFile={selectedFile} />
  </>;
}

function formatDate(formatter: Intl.DateTimeFormat, value: string) {
  const date = new Date(value);
  return Number.isNaN(date.getTime()) ? value : formatter.format(date);
}

function CommitGraph({ row, width, merge }: { row: ReturnType<typeof layoutGitHistory>["rows"][number]; width: number; merge: boolean }) {
  const x = (lane: number) => 12 + lane * 13;
  const colour = (lane: number) => `var(--lane-${lane % 6})`;
  const line = (lane: number, y1: number, y2: number) =>
    <path key={lane} stroke={colour(lane)} d={`M${x(lane)} ${y1}V${y2}`} />;
  return <svg className={styles.graph} viewBox={`0 0 ${width * 13 + 11} 30`} preserveAspectRatio="none" aria-hidden="true">
    <g fill="none" strokeWidth="1.4">
      {row.through.map((lane) => line(lane, 0, 30))}
      {row.enters && line(row.lane, 0, 15)}
      {row.parents.map((lane) => <path key={lane} stroke={colour(lane)} d={`M${x(row.lane)} 15 C${x(row.lane)} 23 ${x(lane)} 21 ${x(lane)} 30`} />)}
    </g>
    <circle cx={x(row.lane)} cy="15" r={merge ? 4 : 3} fill={merge ? "var(--history-row)" : colour(row.lane)} stroke={colour(row.lane)} strokeWidth="1.45" />
  </svg>;
}

function CommitDetails({ cwd, hash, version, onSelectFile, selectedFile }: { cwd: string; hash?: string; version: string; onSelectFile: (file: GitDiffSelection) => void; selectedFile: GitDiffSelection | null }) {
  const { locale, t } = useI18n();
  const detail = useGitResource<GitHistoryCommit>(hash ? url("commit", cwd, { hash }) : null, version);
  const commit = detail.data;
  const date = useMemo(() => new Intl.DateTimeFormat(locale, { dateStyle: "medium", timeStyle: "long" }), [locale]);
  return <section className={`${styles.column} ${styles.details}`} aria-label={t("gitHistory.details")}>
    <div className={styles.columnBar}>
      <h3>{t("gitHistory.files")}</h3>
      {commit && <span className={styles.count}>{commit.files.length}</span>}
    </div>
    {!hash && <p className={styles.hint}>{t("gitHistory.selectCommit")}</p>}
    {hash && (!commit || detail.error) && <LoadState error={detail.error} retry={detail.retry} />}
    {commit && <>
      <div className={styles.fileScroll}>
        {commit.parents.length > 1 && <p className={styles.mergeHint}><GitMerge size={13} aria-hidden="true" />{t("gitHistory.firstParent")}</p>}
        {commit.files.length === 0 && <p className={styles.hint}>{t("gitHistory.noFiles")}</p>}
        <ul className={styles.list}>
          {commit.files.map((file) => <li key={file.path}>
            <button type="button" className={styles.fileRow} title={file.oldPath ? `${file.oldPath} → ${file.path}` : file.path}
              aria-pressed={selectedFile?.scope === "commit" && selectedFile.hash === commit.hash && selectedFile.path === file.path}
              onClick={() => onSelectFile({ scope: "commit", hash: commit.hash, path: file.path, oldPath: file.oldPath })}>
              <span className={styles.fileStatus} data-status={file.status[0]}>{file.status[0]}</span>
              <FileText size={14} aria-hidden="true" />
              <span className={styles.filePath}>{file.path}{file.oldPath && <small>{t("gitHistory.oldPath", { path: file.oldPath })}</small>}</span>
            </button>
          </li>)}
        </ul>
      </div>
      <div className={styles.detailBody}>
        <h3>{t("gitHistory.details")}</h3>
        <dl className={`${styles.metadata} ${styles.commitId}`}>
          <dt>{t("gitHistory.hash")}</dt><dd><code>{commit.hash}</code></dd>
        </dl>
        <div className={styles.message}>{commit.message || t("gitHistory.noSubject")}</div>
        <dl className={styles.metadata}>
          <dt>{t("gitHistory.author")}</dt><dd>{commit.author}{commit.authorEmail && <span className={styles.email}>{` <${commit.authorEmail}>`}</span>}</dd>
          <dt>{t("gitHistory.time")}</dt><dd><time dateTime={commit.authoredAt}>{formatDate(date, commit.authoredAt)}</time></dd>
          {commit.parents.length > 0 && <><dt>{t("gitHistory.parents")}</dt><dd className={styles.parents}>
            {commit.parents.map((parent) => <code key={parent} title={parent}>{parent.slice(0, 8)}</code>)}
          </dd></>}
        </dl>
        <ContainingBranches branches={commit.containingBranches} />
      </div>
    </>}
  </section>;
}

function ContainingBranches({ branches }: { branches: GitHistoryBranch[] }) {
  const { t } = useI18n();
  return <div className={styles.containingBranches}>
    <h4>{t("gitHistory.containingBranches")}</h4>
    {branches.length === 0 && <p className={styles.branchEmpty}>{t("gitHistory.noContainingBranches")}</p>}
    {REF_GROUPS.slice(0, 2).map(([prefix, label]) => {
      const group = branches.filter((branch) => branch.name.startsWith(prefix));
      if (!group.length) return null;
      return <div key={prefix} className={styles.branchGroup}>
        <h5>{t(label)} <span className={styles.count}>{group.length}</span></h5>
        <ul className={styles.branchList}>
          {group.map((branch) => <li key={branch.name} className={styles.branchLabel} title={branch.name}>
            <GitBranch size={13} aria-hidden="true" />
            <code>{shortRef(branch.name)}</code>
            {branch.isTip && <span className={styles.branchTip}>{t("gitHistory.branchTip")}</span>}
          </li>)}
        </ul>
      </div>;
    })}
  </div>;
}
