const MAX_ENTRIES = 100;
const MAX_REPOSITORIES = 20;

interface GitOperationResult {
  label: string;
  target?: string;
  detail?: string;
  status: "success" | "failure";
}

export interface GitOperationEntry extends GitOperationResult {
  id: number;
  timestamp: number;
}

// 存在窗口内存里，切换标签或离开工作区不会丢失，也不把 Git 错误输出写到磁盘。
const byRepository = new Map<string, readonly GitOperationEntry[]>();
const empty: readonly GitOperationEntry[] = [];
const listeners = new Set<() => void>();
let nextId = 0;

export function gitOperationEntries(cwd: string): readonly GitOperationEntry[] {
  return byRepository.get(cwd) ?? empty;
}

export function subscribeGitOperations(listener: () => void) {
  listeners.add(listener);
  return () => { listeners.delete(listener); };
}

export function gitOperationError(reason: unknown, secret?: string) {
  const message = reason instanceof Error ? reason.message : String(reason);
  const redacted = secret ? message.replaceAll(secret, "••••") : message;
  // Git 及远端可能在错误里回显完整地址；不保留 URL 用户信息或查询参数。
  return redacted.replace(/([\w+.-]+:\/\/)[^\s'"<>]+/g, (url, protocol: string) => {
    const address = url.slice(protocol.length).split(/[?#]/, 1)[0];
    const slash = address.indexOf("/");
    const authority = slash === -1 ? address : address.slice(0, slash);
    return protocol + authority.slice(authority.lastIndexOf("@") + 1) + (slash === -1 ? "" : address.slice(slash));
  });
}

export function recordGitOperation(cwd: string, result: GitOperationResult) {
  const entry = { ...result, id: ++nextId, timestamp: Date.now(), target: result.target?.slice(0, 512), detail: result.detail?.slice(0, 4000) };
  const entries = gitOperationEntries(cwd);
  byRepository.delete(cwd);
  byRepository.set(cwd, [entry, ...entries.slice(0, MAX_ENTRIES - 1)]);
  if (byRepository.size > MAX_REPOSITORIES) byRepository.delete(byRepository.keys().next().value!);
  listeners.forEach((listener) => listener());
}
