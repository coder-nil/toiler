import assert from "node:assert/strict";
import test from "node:test";
import { createJiti } from "jiti";

const { listenForNativeEditorSelectAll } = await createJiti(import.meta.url).import("../lib/editor-select-all.ts");

test("原生全选仅由聚焦且已加载的文件编辑器接管，并选中整个模型", (t) => {
  const window = new EventTarget();
  const previous = Object.getOwnPropertyDescriptor(globalThis, "window");
  Object.defineProperty(globalThis, "window", { configurable: true, value: window });
  t.after(() => previous ? Object.defineProperty(globalThis, "window", previous) : Reflect.deleteProperty(globalThis, "window"));

  const selectAll = () => window.dispatchEvent(new Event("toiler:editor-select-all", { cancelable: true }));
  const fullRange = { startLineNumber: 1, startColumn: 1, endLineNumber: 200, endColumn: 7 };
  const selections = [];
  let focused = false;
  let model = null;
  const remove = listenForNativeEditorSelectAll({
    hasTextFocus: () => focused,
    getModel: () => model,
    setSelection: (range) => selections.push(range),
  });

  focused = true;
  assert.equal(selectAll(), true, "未加载文件时不接管");
  model = { getFullModelRange: () => fullRange };
  focused = false;
  assert.equal(selectAll(), true, "其他输入框保留原生全选");
  focused = true;
  assert.equal(selectAll(), false, "编辑器已接管，不再触发原生全选");
  remove();
  assert.equal(selectAll(), true, "关闭编辑器后不再接管");
  assert.deepEqual(selections, [fullRange]);
});
