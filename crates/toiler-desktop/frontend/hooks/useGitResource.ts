import { useEffect, useState } from "react";
import { readApiJson } from "@/lib/api-json";

export async function requestGitResource<T>(uri: string, signal: AbortSignal) {
  return readApiJson<T>(await fetch(uri, { signal, cache: "no-store" }));
}

export function useGitResource<T>(uri: string | null, version: string | number = 0) {
  const [attempt, setAttempt] = useState(0);
  const [result, setResult] = useState<{ uri: string; data?: T; error?: string }>();
  useEffect(() => {
    if (!uri) return;
    const controller = new AbortController();
    void requestGitResource<T>(uri, controller.signal).then(
      (data) => { if (!controller.signal.aborted) setResult({ uri, data }); },
      (error: unknown) => {
        if (controller.signal.aborted) return;
        const message = error instanceof Error ? error.message : String(error);
        setResult((previous) => ({ uri, data: previous?.uri === uri ? previous.data : undefined, error: message }));
      },
    );
    return () => controller.abort();
  }, [uri, version, attempt]);
  // 仅切换仓库、筛选条件或文件时隐藏旧内容。刷新和重试仍显示同一资源的最后一次成功结果。
  const current = result?.uri === uri ? result : undefined;
  return { data: current?.data, error: current?.error, retry: () => setAttempt((value) => value + 1) };
}
