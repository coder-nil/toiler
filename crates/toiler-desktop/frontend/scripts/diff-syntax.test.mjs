import assert from "node:assert/strict";
import test from "node:test";
import { createJiti } from "jiti";

const jiti = createJiti(import.meta.url);
const { highlightDiffFile } = await jiti.import("../lib/diff-syntax.ts");
const { parseUnifiedPatch } = await jiti.import("../lib/patch.ts");
const parse = (...lines) => parseUnifiedPatch(lines.join("\n"))[0];
const tokenHas = (tokens, text, name) => tokens?.some((token) => token.text.includes(text) && token.classes.includes(name));

test("两侧按各自的文件名选择语法，不丢失原有文本和空白", () => {
  const file = parse('--- "a/old.rs"', '+++ "b/new.tsx"', "@@ -1 +1 @@", '-\tlet number = 3;', '+\tconst tag = <span title="a & b" />;');
  const [row] = file.rows.filter(({ type }) => type === "line");
  const syntax = highlightDiffFile(file, "new.tsx");
  const left = syntax.get(row.left);
  const right = syntax.get(row.right);
  assert.ok(tokenHas(left, "let", "keyword"));
  assert.ok(tokenHas(left, "3", "number"));
  assert.ok(tokenHas(right, "const", "keyword"));
  assert.ok(tokenHas(right, "span", "tag"));
  for (const [cell, tokens] of [[row.left, left], [row.right, right]]) {
    assert.equal(tokens.map(({ text }) => text).join(""), cell.text);
  }
});

test("多行注释保留上下文，只影响该侧与该处差异块", () => {
  const file = parse("@@ -1,3 +1,3 @@", " /* start", "-old", "+new", " end */", "@@ -20 +20 @@", "-const old = 1;", "+const current = 2;");
  const [, changed, , next] = file.rows.filter(({ type }) => type === "line");
  const syntax = highlightDiffFile(file, "example.ts");
  assert.ok(tokenHas(syntax.get(changed.left), "old", "comment"));
  assert.ok(tokenHas(syntax.get(changed.right), "new", "comment"));
  assert.ok(tokenHas(syntax.get(next.right), "const", "keyword"));
});

test("某一侧单独新增代码时，空单元不会影响另一侧的语法", () => {
  const file = parse("--- /dev/null", "+++ b/main.py", "@@ -0,0 +1,2 @@", "+# hi", "+return True");
  const [, row] = file.rows.filter(({ type }) => type === "line");
  const syntax = highlightDiffFile(file, "main.py");
  assert.equal(syntax.get(row.left), undefined);
  assert.ok(tokenHas(syntax.get(row.right), "return", "keyword"));
});

test("未知文件和超长压缩行保留纯文本", () => {
  const file = parse("@@ -1 +1 @@", "-const old = 1;", `+const next = \"${"x".repeat(16_384)}\";`);
  const row = file.rows[1];
  assert.equal(highlightDiffFile(file, "file.unknown-extension").get(row.left), undefined);
  const syntax = highlightDiffFile(file, "main.mjs");
  assert.ok(tokenHas(syntax.get(row.left), "const", "keyword"));
  assert.equal(syntax.get(row.right), undefined);
});
