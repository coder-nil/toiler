import assert from "node:assert/strict";
import test from "node:test";
import { createJiti } from "jiti";

const jiti = createJiti(import.meta.url);
const { buildChatRenderUnits, shouldExpandTurnProcess } = await jiti.import("../lib/chat-render-units.ts");
const { splitFinalAssistantBlocks } = await jiti.import("../lib/message-display.ts");

// 消息夹具：与 useAgentSession 落盘后的形状一致（工具调用是独立的 assistant 条目，
// 结果作为配对的 toolResult，用户引导/提问都是 role=user 的分组锚点）。
const user = (text) => ({ role: "user", content: text });
const assistantTool = (id) => ({
  role: "assistant",
  content: [{ type: "toolCall", toolCallId: id, toolName: "read", input: {} }],
  stopReason: "toolUse",
});
const assistantText = (text) => ({ role: "assistant", content: [{ type: "text", text }], stopReason: "stop" });
const toolResult = (id) => ({ role: "toolResult", toolCallId: id, content: [] });

// 复现 ChatWindow renderTurnUnit 的展开判定：有最终回答与否 + 是否落在转录末尾。
function turnDefaultExpanded(messages, unit) {
  const split = splitFinalAssistantBlocks(messages[unit.finalAssistantIdx]);
  const hasFinalAnswer = split.answerBlocks.length > 0;
  return shouldExpandTurnProcess(unit.endIdx, messages.length, hasFinalAnswer);
}

test("引导（steer）打断的前一轮收进过程组，不再摊开", () => {
  // 提问 → 两轮工具 → 用户引导送达，运行仍在继续（后面还有引导消息与新回答）。
  const messages = [
    user("帮我重构登录"),
    assistantTool("a"), toolResult("a"),
    assistantTool("b"), toolResult("b"),
    user("改成用 session 而不是 cookie"),
    assistantText("好的，改用 session"),
  ];

  const units = buildChatRenderUnits(messages, { liveTail: true });
  // 前一轮应折叠成单个 turn 单元（才有「处理详情」可收起），而不是逐条摊开。
  const first = units[0];
  assert.equal(first.kind, "turn", "被打断的前一轮应合并为 turn 单元");
  assert.equal(first.userIdx, 0);
  assert.equal(first.endIdx, 5, "前一轮止于引导消息之前");
  // 关键回归点：前一轮没有最终回答，但已不是转录末尾 → 默认收起。
  assert.equal(turnDefaultExpanded(messages, first), false, "被打断的前一轮应默认收起");
});

test("刚被中止、还没有回答的末尾一轮保持展开", () => {
  const messages = [
    user("帮我重构"),
    assistantTool("a"), toolResult("a"),
  ];

  const units = buildChatRenderUnits(messages, { liveTail: false });
  const turn = units[0];
  assert.equal(turn.kind, "turn");
  // 落在转录末尾且没有最终回答（刚中止）→ 保持展开，方便回看中止前的过程。
  assert.equal(turnDefaultExpanded(messages, turn), true, "末尾的无回答一轮应保持展开");
});

test("正常完成的一轮收起过程组", () => {
  const messages = [
    user("你好"),
    assistantTool("a"), toolResult("a"),
    assistantText("你好！"),
  ];

  const units = buildChatRenderUnits(messages, { liveTail: false });
  const turn = units[0];
  assert.equal(turn.kind, "turn");
  // 有最终回答 → 收起（与既有行为一致）。
  assert.equal(turnDefaultExpanded(messages, turn), false, "有回答的一轮应收起");
});

test("运行中的当前轮（liveTail）逐条摊开，不折叠", () => {
  const messages = [
    user("帮我重构"),
    assistantTool("a"), toolResult("a"),
    assistantTool("b"),
  ];

  const units = buildChatRenderUnits(messages, { liveTail: true });
  // 末尾这一轮仍在运行 → 每条消息独立渲染，过程组保持打开。
  assert.deepEqual(units.map((u) => u.kind), ["message", "message", "message", "message"]);
});
