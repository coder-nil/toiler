"use client";

import { useSyncExternalStore } from "react";
import { createMobileSnapshotReader } from "@/lib/panel-layout";

// 移动断点（640px，与 app/globals.css 同源）在 lib/panel-layout.ts 里判定。
//
// 不再用 matchMedia("(max-width: 640px)")：窗口最小化/隐藏时 WebView 会把布局
// 报成空（0 宽），媒体查询会命中「640px 以下」，于是 isMobile 翻成 true ——
// AppShell 收到就执行 setSidebarOpen(false)，还原窗口后侧边栏不会自动回来。
// 隐藏状态、以及 0 宽这类量不出来的读数，本来就不是「窗口变窄」的证据。
const readMobileSnapshot = createMobileSnapshotReader(() => {
  if (typeof window === "undefined") return 0;
  if (document.visibilityState === "hidden") return 0;
  return window.innerWidth;
});

function subscribe(cb: () => void): () => void {
  if (typeof window === "undefined") return () => {};
  // 断点变化只可能来自视口尺寸变化；回到前台时再核对一次，防止后台期间
  // 尺寸变过但没有事件送达。
  window.addEventListener("resize", cb);
  document.addEventListener("visibilitychange", cb);
  return () => {
    window.removeEventListener("resize", cb);
    document.removeEventListener("visibilitychange", cb);
  };
}

function getSnapshot(): boolean {
  if (typeof window === "undefined") return false;
  return readMobileSnapshot();
}

function getServerSnapshot(): boolean {
  return false;
}

/**
 * Returns true when the viewport is at or below the mobile breakpoint.
 * SSR-safe: renders as desktop (false) on the server and first client paint,
 * then syncs to the real viewport after hydration.
 */
export function useIsMobile(): boolean {
  return useSyncExternalStore(subscribe, getSnapshot, getServerSnapshot);
}
