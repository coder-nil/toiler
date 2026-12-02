import assert from "node:assert/strict";
import test from "node:test";
import { createJiti } from "jiti";

const jiti = createJiti(import.meta.url);
const { diffNavigationMarks, diffNavigationScrollTop, findDiffNavigationRow, resolveDiffNavigationViewport } = await jiti.import("../lib/diff-navigation.ts");

const row = (top, bottom, removed = false, added = false) => ({ top, bottom, removed, added });

test("导航按实际高度定位换行内容，也能命中未修改的上下文行", () => {
  const rows = [row(15, 35), row(35, 115, true, true), row(115, 135)];
  assert.deepEqual([0, 20, 35, 105, 115, 150].map((y) => findDiffNavigationRow(rows, y)), [0, 0, 1, 1, 2, 2]);
});

test("点击区块标题的空隙时定位到较近的文本行", () => {
  const rows = [row(20, 40), row(80, 100)];
  assert.deepEqual([45, 59, 60, 75].map((y) => findDiffNavigationRow(rows, y)), [0, 0, 1, 1]);
  assert.equal(findDiffNavigationRow([], 20), -1);
});

test("跳转将行置于可见内容中间，首尾及无溢出时限制滚动距离", () => {
  const viewportHeight = 100;
  assert.equal(diffNavigationScrollTop(row(5, 25), 500, viewportHeight), 0);
  assert.equal(diffNavigationScrollTop(row(210, 250), 500, viewportHeight), 180);
  assert.equal(diffNavigationScrollTop(row(480, 500), 500, viewportHeight), 400);
  assert.equal(diffNavigationScrollTop(row(10, 20), 50, viewportHeight), 0);
});

test("拖动视口以实际滑块位置换算滚动量，首尾不会越界", () => {
  const viewport = resolveDiffNavigationViewport(500, 100, 160);
  assert.equal(viewport.height, 20);
  assert.equal(viewport.top, 32);
  assert.equal(viewport.scrollTopAt(viewport.top), 160);
  assert.equal(viewport.scrollTopAt(viewport.top + 10), 210);
  assert.equal(viewport.scrollTopAt(-10), 0);
  assert.equal(viewport.scrollTopAt(100), 400);
});

test("最小尺寸的滑块仍可拖到补丁底部，无溢出时不会滚动", () => {
  const tiny = resolveDiffNavigationViewport(10_000, 100, 9_900);
  assert.equal(tiny.height, 2);
  assert.equal(tiny.top, 98);
  assert.equal(tiny.scrollTopAt(tiny.top), 9_900);
  const full = resolveDiffNavigationViewport(50, 100, 0);
  assert.equal(full.height, 100);
  assert.equal(full.top, 0);
  assert.equal(full.scrollTopAt(3), 0);
});

test("差异标记分别绘制两侧并合并相邻区间，不标记上下文行", () => {
  const rows = [row(0, 20, true), row(20, 40, true, true), row(40, 60), row(60, 80, false, true)];
  assert.deepEqual(diffNavigationMarks(rows, "removed", 80, 40), [{ start: 0, end: 20 }]);
  assert.deepEqual(diffNavigationMarks(rows, "added", 80, 40), [{ start: 10, end: 20 }, { start: 30, end: 40 }]);
});

test("长补丁中的单行变化有最小标记高度，边缘不会被裁掉", () => {
  const rows = [row(0, 1, true), row(999, 1000, false, true)];
  assert.deepEqual(diffNavigationMarks(rows, "removed", 1000, 20), [{ start: 0, end: 2 }]);
  assert.deepEqual(diffNavigationMarks(rows, "added", 1000, 20), [{ start: 18, end: 20 }]);
  assert.deepEqual(diffNavigationMarks(rows, "added", 1000, 0), []);
});
