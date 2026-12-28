import assert from "node:assert/strict";
import test from "node:test";
import { createJiti } from "jiti";

const { readGitPanelStatus } = await createJiti(import.meta.url).import("../lib/git-panel-status.ts");
const summary = { branch: "main", changes: { files: ["文件.txt"], additions: null, deletions: null } };
const stats = { additions: 3, deletions: 1 };
const encode = (type, data) => new TextEncoder().encode(`${JSON.stringify({ type, data })}\n`);

function streamResponse() {
  let controller;
  const body = new ReadableStream({ start(value) { controller = value; } });
  const response = new Response(body, { headers: { "Content-Type": "application/x-ndjson; charset=utf-8" } });
  return { response, controller };
}

test("行数尚未到达时先交付变更清单，也能读取跨分块的中文文件名", { timeout: 2000 }, async () => {
  const { response, controller } = streamResponse();
  const first = Promise.withResolvers();
  const result = readGitPanelStatus(response, first.resolve, "");
  const bytes = encode("summary", summary);
  const cut = bytes.indexOf(0xe6) + 1;
  controller.enqueue(bytes.slice(0, cut));
  controller.enqueue(bytes.slice(cut));
  assert.deepEqual(await first.promise, summary);
  controller.enqueue(encode("lineStats", stats));
  controller.close();
  assert.deepEqual(await result, { ...summary, changes: { ...summary.changes, ...stats } });
});

test("行数帧丢失时报错，但先前显示的清单不受影响", async () => {
  const { response, controller } = streamResponse();
  const seen = [];
  const result = readGitPanelStatus(response, (data) => seen.push(data), "");
  controller.enqueue(encode("summary", summary));
  controller.close();
  await assert.rejects(result, /Incomplete Git status stream/);
  assert.deepEqual(seen, [summary]);
});

test("兼容完整 JSON 响应和服务端 JSON 错误", async () => {
  const full = { ...summary, changes: { ...summary.changes, ...stats } };
  const showSummary = () => assert.fail("普通 JSON 没有中间帧");
  assert.deepEqual(await readGitPanelStatus(Response.json(full), showSummary, ""), full);
  await assert.rejects(readGitPanelStatus(Response.json({ error: "Access denied" }, { status: 403 }), showSummary, ""), /Access denied/);
});
