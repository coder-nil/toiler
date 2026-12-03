"use client";

import { useId, useLayoutEffect, useRef } from "react";
import { createPortal } from "react-dom";
import { GitBranch } from "lucide-react";
import { useI18n } from "@/hooks/useI18n";
import { matchesPrimaryShortcut } from "@/lib/keyboard-shortcuts";
import styles from "./GitRepositoryPicker.module.css";

export interface GitRepositoryDirectory {
  path: string;
  relativePath: string;
}

export function GitRepositoryPicker({ cwd, repositories, truncated, onSelect, onCancel }: {
  cwd: string;
  repositories: GitRepositoryDirectory[];
  truncated: boolean;
  onSelect: (repository: GitRepositoryDirectory) => void;
  onCancel: () => void;
}) {
  const { t } = useI18n();
  const titleId = useId();
  const descriptionId = useId();
  const dialog = useRef<HTMLDialogElement>(null);
  const list = useRef<HTMLUListElement>(null);

  useLayoutEffect(() => {
    const element = dialog.current;
    element?.showModal();
    list.current?.querySelector("button")?.focus();
    return () => { if (element?.open) element.close(); };
  }, []);

  const cancel = () => {
    dialog.current?.close();
    onCancel();
  };

  return createPortal(
    <dialog ref={dialog} className={styles.dialog} data-git-repository-picker
      aria-labelledby={titleId} aria-describedby={descriptionId}
      onCancel={(event) => { event.preventDefault(); cancel(); }}
      onKeyDown={(event) => {
        if (matchesPrimaryShortcut(event, "toggleGitWorkspace")) {
          event.preventDefault();
          if (!event.repeat) cancel();
          return;
        }
        if (!["ArrowUp", "ArrowDown", "Home", "End"].includes(event.key)) return;
        const rows = Array.from(list.current?.querySelectorAll("button") ?? []);
        const current = rows.indexOf(document.activeElement as HTMLButtonElement);
        if (current < 0) return;
        event.preventDefault();
        const next = event.key === "Home" ? 0 : event.key === "End" ? rows.length - 1
          : Math.max(0, Math.min(rows.length - 1, current + (event.key === "ArrowUp" ? -1 : 1)));
        rows[next]?.focus();
      }}>
      <div className={styles.layout}>
        <header className={styles.header}>
          <h2 id={titleId}>{t("gitWorkspace.chooseRepository")}</h2>
          <p id={descriptionId} title={cwd}>{cwd}</p>
        </header>
        <ul ref={list} className={styles.list}>
          {repositories.map((repository) => (
            <li key={repository.path}>
              <button type="button" title={repository.path} onClick={() => {
                // 先恢复焦点，Git 工作区才会记住返回聊天时应聚焦的原控件。
                dialog.current?.close();
                onSelect(repository);
              }}>
                <GitBranch size={16} aria-hidden="true" />
                <span>{repository.relativePath === "." ? t("gitWorkspace.projectRoot") : repository.relativePath}</span>
              </button>
            </li>
          ))}
        </ul>
        <footer className={styles.footer}>
          {truncated && <p>{t("gitWorkspace.repositoryScanLimited")}</p>}
          <button type="button" onClick={cancel}>{t("sidebar.cancel")}</button>
        </footer>
      </div>
    </dialog>, document.body,
  );
}
