import { findFinalAssistantIndex } from "./message-display";
import { isGroupAnchorMessage } from "./session-paging";
import type { AgentMessage } from "./types";

/**
 * One screen unit of the chat transcript.
 *
 * A completed turn collapses into a single unit (prompt → collapsible process
 * group → final answer) so paging never renders half a turn. Anything outside
 * a collapsed turn is its own unit.
 *
 * Building these is cheap index arithmetic; the expensive part (JSX, markdown,
 * highlighting) only runs for the units inside the visible window.
 */
export type ChatRenderUnit =
  | { kind: "message"; startIdx: number; idx: number }
  | { kind: "turn"; startIdx: number; userIdx: number; endIdx: number; finalAssistantIdx: number };

export interface ChatRenderUnitOptions {
  /** A run is in flight or streaming, so the last turn is rendered expanded. */
  liveTail?: boolean;
}

function indexOfLastAnchor(messages: AgentMessage[]): number {
  for (let index = messages.length - 1; index >= 0; index -= 1) {
    if (isGroupAnchorMessage(messages[index])) return index;
  }
  return -1;
}

function pushRange(units: ChatRenderUnit[], messages: AgentMessage[], from: number, to: number): void {
  for (let idx = from; idx < to; idx += 1) units.push({ kind: "message", startIdx: idx, idx });
}

export function buildChatRenderUnits(
  messages: AgentMessage[],
  options: ChatRenderUnitOptions = {},
): ChatRenderUnit[] {
  const units: ChatRenderUnit[] = [];
  const lastAnchorIdx = indexOfLastAnchor(messages);

  for (let idx = 0; idx < messages.length;) {
    if (!isGroupAnchorMessage(messages[idx])) {
      units.push({ kind: "message", startIdx: idx, idx });
      idx += 1;
      continue;
    }

    const userIdx = idx;
    let endIdx = userIdx + 1;
    while (endIdx < messages.length && !isGroupAnchorMessage(messages[endIdx])) endIdx += 1;

    const finalAssistantIdx = findFinalAssistantIndex(messages, userIdx, endIdx);
    if (finalAssistantIdx === -1) {
      pushRange(units, messages, userIdx, endIdx);
      idx = endIdx;
      continue;
    }

    // The turn that is still running keeps every entry standalone: its process
    // group stays open and its answer is not folded yet.
    const isLiveTail = Boolean(options.liveTail)
      && endIdx === messages.length
      && userIdx === lastAnchorIdx;
    if (isLiveTail) {
      pushRange(units, messages, userIdx, endIdx);
      idx = endIdx;
      continue;
    }

    units.push({ kind: "turn", startIdx: userIdx, userIdx, endIdx, finalAssistantIdx });
    idx = endIdx;
  }

  return units;
}

/**
 * 一轮的过程组（思考 + 中间正文 + 工具调用）默认是否展开。
 *
 * 只有「落在转录末尾、且没有最终回答」的那一轮才默认展开——典型是刚被中止、
 * 还没产出回答，保持展开方便回看它中止前做了什么。其余一律收起：被用户引导
 * （steer）或新提问打断的前一轮，用户已把话题引到下一轮，旧过程应收进
 * 「处理详情」，而不是摊在屏幕上。最终回答永远渲染在折叠组之外，不受这里影响。
 */
export function shouldExpandTurnProcess(endIdx: number, messageCount: number, hasFinalAnswer: boolean): boolean {
  return endIdx >= messageCount && !hasFinalAnswer;
}
