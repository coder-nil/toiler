import assert from "node:assert/strict";
import test from "node:test";
import { createJiti } from "jiti";

const { hasTaggedSections, splitPromptSections } = await createJiti(import.meta.url)
  .import("../lib/prompt-sections.ts");

test("角色及回复语言合并显示为首个分节", () => {
  const role = "你是专业编程助手；始终使用简体中文回复，除非用户明确要求其他语言。";
  const sections = splitPromptSections(`<role>\n${role}\n</role>\n\n<cwd>\n/tmp/demo\n</cwd>`);

  assert.equal(hasTaggedSections(sections), true);
  assert.deepEqual(sections.map(({ tag, body }) => ({ tag, body })), [
    { tag: "role", body: role },
    { tag: "cwd", body: "/tmp/demo" },
  ]);
});
