import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import test from "node:test";
import { createJiti } from "jiti";

const jiti = createJiti(import.meta.url);
const { getShortcutDisplayCombos, KEYBOARD_SHORTCUT_GROUPS, KEYBOARD_SHORTCUTS, matchesPrimaryShortcut } = await jiti.import("../lib/keyboard-shortcuts.ts");
const { isMacPlatform } = await jiti.import("../lib/platform-key.ts");
const { interpolateMessage } = await jiti.import("../lib/i18n/format.ts");
const { enLocale } = await jiti.import("../lib/i18n/messages/en.ts");
const { zhCNLocale } = await jiti.import("../lib/i18n/messages/zh-CN.ts");

const byId = new Map(KEYBOARD_SHORTCUTS.map((shortcut) => [shortcut.id, shortcut]));

test("快捷键目录中的每条说明都归入有效分组，且有中英文文案", () => {
  const groups = new Set(KEYBOARD_SHORTCUT_GROUPS.map(({ id }) => id));
  assert.equal(groups.size, KEYBOARD_SHORTCUT_GROUPS.length);
  assert.equal(byId.size, KEYBOARD_SHORTCUTS.length);
  for (const group of KEYBOARD_SHORTCUT_GROUPS) {
    assert.ok(KEYBOARD_SHORTCUTS.some((shortcut) => shortcut.group === group.id), group.id);
  }
  for (const shortcut of KEYBOARD_SHORTCUTS) {
    assert.ok(groups.has(shortcut.group), shortcut.id);
    assert.ok(shortcut.combos.length > 0 && shortcut.combos.every((combo) => combo.length > 0), shortcut.id);
  }
  for (const locale of [zhCNLocale, enLocale]) {
    for (const { labelKey, noteKey } of [...KEYBOARD_SHORTCUT_GROUPS, ...KEYBOARD_SHORTCUTS]) {
      for (const key of [labelKey, noteKey].filter(Boolean)) {
        assert.ok(locale.messages[key]?.trim(), `${locale.id}: ${key}`);
      }
    }
  }
});

test("设置收录消息刷新、原生窗口缩放和各工作区的常用按键", () => {
  const expected = {
    "refresh-chat": [["Ctrl/Cmd", "R"], ["F5"]],
    "zoom-in": [["Ctrl/Cmd", "+"], ["Ctrl/Cmd", "="]],
    "zoom-out": [["Ctrl/Cmd", "-"]],
    "reset-zoom": [["Ctrl/Cmd", "0"]],
    "find-in-file": [["Ctrl/Cmd", "F"]],
    "previous-file-match": [["Shift", "Enter"]],
    "save-file": [["Ctrl/Cmd", "S"]],
    "redo-edit": [["Ctrl/Cmd", "Shift", "Z"], ["Ctrl", "Y"]],
    "git-history-context-menu": [["Shift", "F10"], ["ContextMenu"]],
    "resize-panel-limits": [["Home"], ["End"]],
    "exit-export-view": [["Escape"]],
  };
  for (const [id, combos] of Object.entries(expected)) {
    assert.deepEqual(byId.get(id)?.combos, combos, id);
  }
});

test("侧栏快捷键识别 Ctrl/Cmd+B，并复用按钮的开关逻辑", () => {
  const event = { key: "b", code: "KeyB", ctrlKey: false, metaKey: false, altKey: false, shiftKey: false };
  assert.equal(matchesPrimaryShortcut({ ...event, ctrlKey: true }, "toggleSidebar"), true);
  assert.equal(matchesPrimaryShortcut({ ...event, metaKey: true }, "toggleSidebar"), true);
  assert.equal(matchesPrimaryShortcut(event, "toggleSidebar"), false);
  assert.equal(matchesPrimaryShortcut({ ...event, ctrlKey: true, shiftKey: true }, "toggleSidebar"), false);

  const shell = readFileSync(new URL("../components/AppShell.tsx", import.meta.url), "utf8");
  const hook = readFileSync(new URL("../hooks/useKeyboardShortcuts.ts", import.meta.url), "utf8");
  assert.ok(/useGlobalKeyboardShortcuts\(\{\n(?:[^\n]*\n)*?\s+onToggleSidebar: handleSidebarToggle,/.test(shell), "快捷键应调用侧栏开关");
  assert.ok(/const handleSidebarToggle = useCallback\(\(\) => \{[\s\S]*?setSidebarOpen\(\(open\) => !open\);/.test(shell), "侧栏开关应反转当前状态");
  assert.ok(/matchesPrimaryShortcut\(e, "toggleSidebar"\)\) \{[^}]*if \(!e\.repeat\) onToggleSidebar\(\);/.test(hook), "长按不应反复切换侧栏");
});

for (const [platform, primary, alt, shift] of [
  ["MacIntel", "⌘", "⌥", "⇧"],
  ["Win32", "Ctrl", "Alt", "Shift"],
  ["Linux x86_64", "Ctrl", "Alt", "Shift"],
]) {
  test(`${platform} 只显示对应的修饰键和重做组合`, (t) => {
    t.mock.getter(globalThis, "navigator", () => ({ platform }));
    const isMac = isMacPlatform();
    const display = (id) => getShortcutDisplayCombos(byId.get(id), isMac);

    assert.deepEqual(display("new-session"), [[primary, "N"]]);
    assert.deepEqual(display("toggle-sidebar"), [[primary, "B"]]);
    assert.deepEqual(display("refresh-chat"), [[primary, "R"], ["F5"]]);
    assert.equal(byId.get("select-all-file")?.group, "editor");
    assert.deepEqual(display("select-all-file"), [[primary, "A"]]);
    assert.deepEqual(display("steer-response"), [[alt, "F"]]);
    assert.deepEqual(display("redo-edit"), isMac ? [[primary, shift, "Z"]] : [[primary, shift, "Z"], ["Ctrl", "Y"]]);
    assert.deepEqual(display("redo-file-edit"), isMac ? [[primary, "U"], [primary, "Y"]] : [[primary, "U"]]);
    for (const shortcut of KEYBOARD_SHORTCUTS) {
      assert.ok(getShortcutDisplayCombos(shortcut, isMac).length > 0, shortcut.id);
    }
    for (const locale of [zhCNLocale, enLocale]) {
      const note = interpolateMessage(locale.messages[byId.get("queue-followup").noteKey], { primary, alt });
      assert.ok(note.includes(`${alt} + Enter`) && note.includes(primary), locale.id);
      assert.doesNotMatch(note, /Ctrl\/Cmd|Ctrl or Cmd|Ctrl 或 Cmd|\{\w+\}/);
    }
  });
}
