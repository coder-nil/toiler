import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import test from "node:test";
import { createJiti } from "jiti";

const layout = await createJiti(import.meta.url).import("../lib/panel-layout.ts");
const hookSource = await readFile(new URL("../hooks/useIsMobile.ts", import.meta.url), "utf8");
const shellSource = await readFile(new URL("../components/AppShell.tsx", import.meta.url), "utf8");

// 最小化的 WebView 会把布局报成空（0 宽，见 hooks/useAgentSession.ts 的
// clientHeight === 0 判断）。若把 0 宽当成「640px 以下」，isMobile 会在最小化
// 瞬间翻成 true，AppShell 的 `if (isMobile) setSidebarOpen(false)` 随即关掉
// 侧边栏；还原窗口后 isMobile 回到 false，但 sidebarOpen 不会自动恢复，于是
// 每次最小化 + 还原都把侧边栏永久隐藏。
test("空视口（0 宽）不算移动断点", () => {
  assert.equal(layout.isMobileViewportWidth(1280), false);
  assert.equal(layout.isMobileViewportWidth(641), false);
  assert.equal(layout.isMobileViewportWidth(640), true);
  assert.equal(layout.isMobileViewportWidth(390), true);
  assert.equal(layout.isMobileViewportWidth(0), false);
  assert.equal(layout.isMobileViewportWidth(Number.NaN), false);
});

test("最小化期间读到 0 宽不会把快照翻成移动端", () => {
  let width = 1280;
  const readSnapshot = layout.createMobileSnapshotReader(() => width);
  assert.equal(readSnapshot(), false);

  // 最小化：量不出布局
  width = 0;
  assert.equal(readSnapshot(), false);

  // 还原：桌面宽度
  width = 1280;
  assert.equal(readSnapshot(), false);
});

test("最后一次有效宽度会被记住，恢复后仍按真实宽度判档", () => {
  const widths = [390, 0, 0];
  let index = 0;
  const readSnapshot = layout.createMobileSnapshotReader(() => widths[index]);
  // 手机上退到后台（读数为 0）时必须仍然是移动端，不能翻回桌面。
  assert.equal(readSnapshot(), true);
  index = 1;
  assert.equal(readSnapshot(), true);
  index = 2;
  assert.equal(readSnapshot(), true);
  // 转回横屏后按新宽度重新判定。
  widths.push(820);
  index = 3;
  assert.equal(readSnapshot(), false);
});

test("useIsMobile 用 innerWidth 追踪断点，不再依赖 matchMedia", () => {
  // matchMedia 在最小化时的行为不可控（窗口 0 宽即命中 max-width），
  // 所以断点判定必须换成可自证宽度的 innerWidth + 有效宽度记忆。
  // 注释里会提到旧实现，判定只看代码。
  const code = hookSource.replace(/\/\*[\s\S]*?\*\//g, "").replace(/\/\/.*$/gm, "");
  assert.doesNotMatch(code, /matchMedia/);
  assert.match(code, /createMobileSnapshotReader/);
  assert.match(code, /window\.innerWidth/);
  assert.match(code, /document\.visibilityState === "hidden"\) return 0/);
  // 视口尺寸变化与回到前台都要通知订阅者，否则档位会停在旧值上。
  assert.match(code, /window\.addEventListener\("resize", cb\)/);
  assert.match(code, /document\.addEventListener\("visibilitychange", cb\)/);
});

test("AppShell 的自动关侧边栏只应被 isMobile 触发", () => {
  // 这个 effect 的依赖只有 isMobile：它是最小化/还原把侧边栏关掉的唯一入口，
  // 上面几条守住 isMobile 不误翻，这里守住入口没多出来新的关闭条件。
  assert.match(shellSource, /if \(isMobile\) setSidebarOpen\(false\);\n\s*\}, \[isMobile\]\);/);
});
