"use client";

import { useEffect } from "react";
import { matchesPrimaryShortcut } from "@/lib/keyboard-shortcuts";

// ---------------------------------------------------------------------------
// Module-level registry — ChatWindow registers the abort handler here so that
// the global Esc listener in AppShell can call it without prop-drilling.
// ---------------------------------------------------------------------------
let globalAbortHandler: (() => void) | null = null;

/**
 * Register (or clear) the abort handler for the global Esc shortcut.
 * Call this from ChatWindow whenever agentRunning or handleAbort changes.
 */
export function registerAbortHandler(handler: (() => void) | null): void {
  globalAbortHandler = handler;
}

// ---------------------------------------------------------------------------
// Hook: global keyboard shortcuts
// ---------------------------------------------------------------------------

interface UseGlobalKeyboardShortcutsOptions {
  /** Called when Ctrl/Cmd+N is pressed. Receives current cwd. */
  onNewSession?: (cwd: string) => void;
  /** 切换侧边栏的显示状态。 */
  onToggleSidebar?: () => void;
  /** Called when Ctrl/Cmd+` is pressed to toggle the console. */
  onToggleConsole?: () => void;
  /** Called when Ctrl/Cmd+O is pressed to open the directory picker. */
  onOpenDirectory?: () => void;
  /** Called when Ctrl/Cmd+G is pressed to toggle the Git workspace. */
  onToggleGitWorkspace?: () => void;
  /** Git 工作区打开时，Esc 不得中断后台对话。 */
  gitWorkspaceOpen: boolean;
  /** The currently selected project directory (sidebar cwd). */
  activeCwd?: string | null;
}

/**
 * Register global keyboard shortcuts for the application.
 *
 * Shortcuts handled here:
 *   Esc          – stop the running agent (via module-level abort handler)
 *   Ctrl/Cmd+N   – create a new session in the active project directory
 *   Ctrl/Cmd+B   – 显示或隐藏侧边栏
 *   Ctrl/Cmd+`   – toggle the console
 *   Ctrl/Cmd+O   – open the directory picker
 *   Ctrl/Cmd+G   – toggle the Git workspace for the active project
 *
 * Note: Esc inside <textarea> or <input> is deliberately NOT handled here.
 * ChatInput manages its own Esc logic (closing slash / @ file menus, stopping
 * the agent when no menu is open) because it needs intimate knowledge of menu
 * state that is local to that component.
 */
export function useGlobalKeyboardShortcuts(
  options: UseGlobalKeyboardShortcutsOptions,
): void {
<<<<<<< Updated upstream
  const { onNewSession, onToggleSidebar, onToggleConsole, onOpenDirectory, onToggleGitWorkspace, activeCwd } = options;
=======
  const { onNewSession, onShowSidebar, onToggleConsole, onOpenDirectory, onToggleGitWorkspace, gitWorkspaceOpen, activeCwd } = options;
>>>>>>> Stashed changes

  useEffect(() => {
    const handler = (e: KeyboardEvent): void => {
      // 提交菜单和重置对话框自己处理键盘，Esc 不应中断后台的会话。
      if (e.target instanceof Element && e.target.closest("[data-git-history-action]")) return;
      // ---- Esc: stop agent ----
      if (e.key === "Escape") {
        // 捕获阶段先于 Git 面板的处理器；直接放行，让菜单、确认框或工作区处理 Esc。
        if (gitWorkspaceOpen || !globalAbortHandler) return;

        const tag = (e.target as HTMLElement)?.tagName;
        // Let textarea/input handle Esc internally (ChatInput menus / stop).
        if (tag === "TEXTAREA" || tag === "INPUT") return;

        e.preventDefault();
        globalAbortHandler();
        return;
      }

      // ---- Ctrl/Cmd+N: new session ----
      if (matchesPrimaryShortcut(e, "newSession")) {
        if (!activeCwd || !onNewSession) return;
        e.preventDefault();
        onNewSession(activeCwd);
        return;
      }

      // ---- Ctrl/Cmd+B：切换侧边栏 ----
      if (matchesPrimaryShortcut(e, "toggleSidebar")) {
        if (!onToggleSidebar) return;
        e.preventDefault();
        if (!e.repeat) onToggleSidebar();
        return;
      }

      // ---- Ctrl/Cmd+`: toggle console ----
      if (matchesPrimaryShortcut(e, "toggleConsole")) {
        if (!onToggleConsole) return;
        e.preventDefault();
        onToggleConsole();
        return;
      }

      // ---- Ctrl/Cmd+O: open directory picker ----
      if (matchesPrimaryShortcut(e, "openDirectory")) {
        if (!onOpenDirectory) return;
        e.preventDefault();
        onOpenDirectory();
        return;
      }

      // ---- Ctrl/Cmd+G: toggle Git workspace ----
      if (matchesPrimaryShortcut(e, "toggleGitWorkspace")) {
        if (!onToggleGitWorkspace) return;
        e.preventDefault();
        onToggleGitWorkspace();
      }
    };

    // Capture before editor/input handlers can stop propagation of browser-level shortcuts.
    document.addEventListener("keydown", handler, true);
    return () => document.removeEventListener("keydown", handler, true);
<<<<<<< Updated upstream
  }, [activeCwd, onNewSession, onToggleSidebar, onToggleConsole, onOpenDirectory, onToggleGitWorkspace]);
=======
  }, [activeCwd, gitWorkspaceOpen, onNewSession, onShowSidebar, onToggleConsole, onOpenDirectory, onToggleGitWorkspace]);
>>>>>>> Stashed changes
}
