import { readApiJson } from "./api-json";

type LineStats = { additions: number; deletions: number };
type Frame<T> = { type: "summary"; data: T } | { type: "lineStats"; data: LineStats };

/** 首帧到达就显示仓库状态；行数只补到同一次请求发出的清单上。 */
export async function readGitPanelStatus<T extends { changes: { additions: number | null; deletions: number | null } }>(
  response: Response,
  showSummary: (summary: T) => void,
  hint: string,
): Promise<T> {
  if (!response.ok || !response.headers.get("content-type")?.startsWith("application/x-ndjson")) {
    return readApiJson<T>(response, { hint });
  }
  if (!response.body) throw new Error("Empty Git status stream");

  const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
  let pending = "";
  let summary: T | undefined;
  try {
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      const lines = (pending + value).split("\n");
      pending = lines.pop() ?? "";
      for (const line of lines) {
        const frame = JSON.parse(line) as Frame<T>;
        if (frame.type === "summary" && !summary) {
          summary = frame.data;
          showSummary(summary);
        } else if (frame.type === "lineStats" && summary) {
          return { ...summary, changes: { ...summary.changes, ...frame.data } };
        } else {
          throw new Error("Unexpected Git status frame");
        }
      }
    }
    throw new Error("Incomplete Git status stream");
  } finally {
    void reader.cancel().catch(() => undefined);
    reader.releaseLock();
  }
}
