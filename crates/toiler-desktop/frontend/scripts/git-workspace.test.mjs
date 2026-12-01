import assert from "node:assert/strict";
import test from "node:test";
import { createJiti } from "jiti";

const jiti = createJiti(import.meta.url);
const { parseUnifiedPatch } = await jiti.import("../lib/patch.ts");

function parse(...lines) {
  return parseUnifiedPatch(lines.join("\n"));
}

function cell(type, lineNo, text) {
  return { type, lineNo, text };
}

const empty = cell("empty", null, "");
const pair = (left, right) => ({ type: "line", left, right });

test("多块差异按各自的行号对齐，保留上下文并为空侧占位", () => {
  const first = "@@ -10,3 +11,4 @@";
  const second = "@@ -30 +32 @@";
  const [file] = parse("--- a/main", "+++ b/main", first, " before", "-old", "+new", "+extra", " after", second, "-a", "+b");
  assert.deepEqual(file.rows, [
    { type: "hunk", text: first },
    pair(cell("context", 10, "before"), cell("context", 11, "before")),
    pair(cell("removed", 11, "old"), cell("added", 12, "new")),
    pair(empty, cell("added", 13, "extra")),
    pair(cell("context", 12, "after"), cell("context", 14, "after")),
    { type: "hunk", text: second },
    pair(cell("removed", 30, "a"), cell("added", 32, "b")),
  ]);
});

test("文件新增和删除只在有内容的一侧显示行号", () => {
  const [added, removed] = parse(
    "--- /dev/null", "+++ b/new", "@@ -0,0 +1 @@", "+new",
    "--- a/old", "+++ /dev/null", "@@ -1 +0,0 @@", "-old",
  );
  assert.deepEqual(added.rows[1], pair(empty, cell("added", 1, "new")));
  assert.deepEqual(removed.rows[1], pair(cell("removed", 1, "old"), empty));
});

test("文件末尾换行标记只标注对应一侧，不拆散同一行的替换", () => {
  const [file] = parse("@@ -1 +1 @@", "-old", "\\ No newline at end of file", "+new");
  assert.deepEqual(file.rows.slice(1), [
    pair({ ...cell("removed", 1, "old"), noNewline: true }, cell("added", 1, "new")),
  ]);
  const [other] = parse("@@ -1 +1 @@", "-old", "+new", "\\ No newline at end of file");
  assert.deepEqual(other.rows.slice(1), [
    pair(cell("removed", 1, "old"), { ...cell("added", 1, "new"), noNewline: true }),
  ]);
});

test("内容行即使形似文件头，也在同一变更块内配对", () => {
  const files = parse("--- a/code", "+++ b/code", "@@ -1 +1 @@", "--- old", "+++ new");
  assert.equal(files.length, 1);
  assert.deepEqual(files[0].rows[1], pair(cell("removed", 1, "-- old"), cell("added", 1, "++ new")));
});

test("纯元数据补丁没有文本行，留给原文回退", () => {
  assert.equal(parse("diff --git a/old b/new", "similarity index 100%", "rename from old", "rename to new"), null);
  assert.equal(parse("diff --git a/pic b/pic", "Binary files a/pic and b/pic differ"), null);
});
