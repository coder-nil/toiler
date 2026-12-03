"use client";

import { useState } from "react";
import { useI18n } from "@/hooks/useI18n";
import styles from "./GitRemoteControls.module.css";

export function GitRemoteControls({ names, name, url, configUrl, disabled, onSelect, onSave, onRemove }: {
  names: string[];
  name: string | null;
  url: string | null;
  configUrl: string | null;
  disabled: boolean;
  onSelect: (name: string) => void;
  onSave: (name: string, url: string, adding: boolean) => Promise<string | null>;
  onRemove: (name: string) => Promise<string | null>;
}) {
  const { t } = useI18n();
  const [mode, setMode] = useState<"add" | "edit" | "remove" | null>(null);
  const [nameDraft, setNameDraft] = useState("");
  const [urlDraft, setUrlDraft] = useState("");
  const button = "git-btn";

  return <div className={styles.controls} onKeyDown={(event) => {
    if (event.key !== "Escape" || !mode || disabled) return;
    event.preventDefault();
    event.stopPropagation();
    setMode(null);
  }}>
    <div className={styles.heading}>
      <label className="git-field-label">
        {t("git.remote")}
        {name && <select className="git-input" value={name} onChange={(event) => onSelect(event.target.value)} disabled={disabled || !!mode}>
          {names.map((item) => <option key={item} value={item}>{item}</option>)}
        </select>}
      </label>
      <button type="button" className={button} disabled={disabled || !!mode} onClick={() => {
        setNameDraft(names.includes("origin") ? "" : "origin");
        setUrlDraft("");
        setMode("add");
      }}>{t("git.addRemote")}</button>
    </div>
    {name && !mode && <div className={styles.address}>
      <code title={url ?? undefined}>{url ?? t("git.noRemoteUrl")}</code>
      <button type="button" className={button} disabled={disabled} onClick={() => { setUrlDraft(configUrl ?? url ?? ""); setMode("edit"); }}>{t("git.editRemote")}</button>
      <button type="button" className={button} disabled={disabled} onClick={() => setMode("remove")}>{t("git.removeRemote")}</button>
    </div>}
    {!name && !mode && <div className="git-hint">{t("git.noRemotes")}</div>}
    {(mode === "add" || mode === "edit") && <form className="git-field" onSubmit={async (event) => {
      event.preventDefault();
      const target = mode === "add" ? nameDraft.trim() : name;
      if (!target || !urlDraft.trim() || disabled) return;
      if (await onSave(target, urlDraft.trim(), mode === "add") === null) setMode(null);
    }}>
      {mode === "add" && <label className="git-field-label">{t("git.remoteName")}
        <input className="git-input" value={nameDraft} onChange={(event) => setNameDraft(event.target.value)} autoFocus required disabled={disabled} />
      </label>}
      <label className="git-field-label">{t("git.remoteUrl")}
        <input className="git-input" value={urlDraft} onChange={(event) => setUrlDraft(event.target.value)} autoFocus={mode === "edit"} required disabled={disabled} spellCheck={false} autoComplete="off" />
      </label>
      <div className="git-actions-row">
        <button type="button" className={button} disabled={disabled} onClick={() => setMode(null)}>{t("git.cancelEditRemote")}</button>
        <button type="submit" className={button} disabled={disabled || !urlDraft.trim() || (mode === "add" && !nameDraft.trim())}>{t("git.saveRemote")}</button>
      </div>
    </form>}
    {name && mode === "remove" && <div className="git-field">
      <div className="git-hint" role="status">{t("git.removeRemoteConfirm", { name })}</div>
      <div className="git-actions-row">
        <button type="button" className={button} autoFocus disabled={disabled} onClick={() => setMode(null)}>{t("git.cancelEditRemote")}</button>
        <button type="button" className={button} data-tone="danger" disabled={disabled} onClick={async () => {
          if (await onRemove(name) === null) setMode(null);
        }}>{t("git.removeRemote")}</button>
      </div>
    </div>}
  </div>;
}
