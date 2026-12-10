/** 桌面升级请求必须带回预览快照，防止确认时版本或提交范围已经变化。 */
export const VERSION_UPGRADE_LEVELS = ["patch", "minor", "major"] as const;
export type VersionUpgradeLevel = typeof VERSION_UPGRADE_LEVELS[number];

export interface VersionUpgradePreview {
  current: string;
  version: string;
  tag: string;
  head: string;
  planId: string;
  files: string[];
  output: string;
  commit?: string;
  useModel?: boolean;
  replacements?: { path: string; before: string; after: string }[];
}

/**
 * 组装升级请求体。
 *
 * `cwd` **不在** body 里：它走查询串（`?cwd=…`），Rust 侧用 `Query<UpgradeParams>`
 * 单独校验路径。两者分开后，参数校验失败与路径校验失败能给出不同提示。
 */
export function versionUpgradeRequest(level: VersionUpgradeLevel, preview?: VersionUpgradePreview, useModel = false) {
  return {
    level,
    dryRun: !preview,
    ...((preview ? preview.useModel : useModel) ? { useModel: true } : {}),
    ...(preview ? { expectedHead: preview.head, expectedVersion: preview.version, expectedPlan: preview.planId } : {}),
  };
}

/** 服务端只接受桌面进程中的本地请求；确认时使用原预览的模式。 */
export async function upgradeProjectVersion(cwd: string, level: VersionUpgradeLevel, preview?: VersionUpgradePreview, useModel = false): Promise<VersionUpgradePreview> {
  const response = await fetch(`/api/version-upgrade?cwd=${encodeURIComponent(cwd)}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(versionUpgradeRequest(level, preview, useModel)),
  });
  const data = await response.json().catch(() => null) as (VersionUpgradePreview & { error?: string }) | null;
  if (!response.ok) {
    throw new Error(data?.error ?? `版本升级失败（HTTP ${response.status}）`);
  }
  if (!data) throw new Error("版本升级返回为空");
  return data;
}
