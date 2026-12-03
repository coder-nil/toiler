import type { editor } from "monaco-editor";

export function listenForNativeEditorSelectAll(
  fileEditor: Pick<editor.ICodeEditor, "hasTextFocus" | "getModel" | "setSelection">,
): () => void {
  const handle = (event: Event) => {
    // 原生菜单只能选中 WebView 输入层；Monaco 的选区必须以完整模型为准。
    // 只接管正文焦点，搜索栏等普通输入框仍按原生行为全选。
    if (event.defaultPrevented || !fileEditor.hasTextFocus()) return;
    const model = fileEditor.getModel();
    if (!model) return;
    fileEditor.setSelection(model.getFullModelRange());
    event.preventDefault();
  };
  window.addEventListener("toiler:editor-select-all", handle);
  return () => window.removeEventListener("toiler:editor-select-all", handle);
}
