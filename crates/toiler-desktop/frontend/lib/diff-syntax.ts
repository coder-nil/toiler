import { refractor } from "refractor/all";
import { getFileExt } from "./file-types";
import type { SplitDiffCell, SplitDiffFile } from "./patch";

const LANGUAGE_ALIASES = new Map([
  ["mjs", "javascript"], ["cjs", "javascript"], ["mts", "typescript"], ["cts", "typescript"],
  ["pyi", "python"], ["rs", "rust"], ["h", "c"], ["hpp", "cpp"], ["htm", "html"], ["svg", "xml"],
  ["jsonl", "json"], ["mdx", "markdown"], ["zsh", "bash"], ["env", "bash"], ["gql", "graphql"], ["tf", "hcl"],
]);
const MAX_HIGHLIGHT_LINE_LENGTH = 16_384;

type HighlightNode = ReturnType<typeof refractor.highlight>["children"][number];

export interface DiffSyntaxToken {
  text: string;
  classes: readonly string[];
}

function syntaxLanguage(path: string): string | null {
  if (path === "/dev/null") return null;
  // Git 可能给补丁头里的路径加引号；扩展名本身仍可以直接识别。
  const unquoted = path.replace(/^"|"$/g, "");
  const name = unquoted.split(/[\\/]/).pop()?.toLowerCase() ?? "";
  const extension = getFileExt(unquoted);
  const language = /^dockerfile(?:\.|$)/.test(name) ? "dockerfile" :
    /^(?:gnumakefile|makefile)$/.test(name) ? "makefile" :
      /^\.env(?:\.|$)/.test(name) ? "bash" :
        name.includes(".") ? LANGUAGE_ALIASES.get(extension) ?? extension : "";
  return refractor.registered(language) && language !== "txt" && language !== "text" ? language : null;
}

function tokenizeLines(nodes: HighlightNode[]): DiffSyntaxToken[][] {
  const lines: DiffSyntaxToken[][] = [[]];
  function visit(node: HighlightNode, inherited: readonly string[]) {
    if (node.type === "element") {
      const classes = node.properties.className;
      const own = Array.isArray(classes) ? classes.filter((name): name is string => typeof name === "string" && name !== "token") : [];
      node.children.forEach((child) => visit(child, inherited.concat(own)));
    } else if (node.type === "text") {
      const parts = node.value.split("\n");
      parts.forEach((text, index) => {
        if (index > 0) lines.push([]);
        if (text) lines[lines.length - 1].push({ text, classes: inherited });
      });
    }
  }
  nodes.forEach((node) => visit(node, []));
  return lines;
}

export function highlightDiffFile(file: SplitDiffFile, fallbackPath: string): WeakMap<SplitDiffCell, DiffSyntaxToken[]> {
  const result = new WeakMap<SplitDiffCell, DiffSyntaxToken[]>();
  const languages = [syntaxLanguage(file.oldPath ?? fallbackPath), syntaxLanguage(file.newPath ?? fallbackPath)];
  if (!languages.some(Boolean)) return result;
  const cells: [SplitDiffCell[], SplitDiffCell[]] = [[], []];
  const flushHunk = () => {
    cells.forEach((side, index) => {
      const language = languages[index];
      // 给压缩文件的超长行保留原文，避免同步语法分析卡住差异面板。
      if (language && side.length > 0 && !side.some((cell) => cell.text.length > MAX_HIGHLIGHT_LINE_LENGTH)) {
        try {
          const lines = tokenizeLines(refractor.highlight(side.map((cell) => cell.text).join("\n"), language).children);
          if (lines.length === side.length) side.forEach((cell, row) => result.set(cell, lines[row]));
        } catch {
          // 语法分析失败时继续显示原始文本，不影响差异与导航。
        }
      }
      side.length = 0;
    });
  };
  for (const row of file.rows) {
    if (row.type === "hunk") flushHunk();
    else {
      // 两侧单独按块分析，保留多行语法，但不把被补丁省略的区段视为连续代码。
      if (row.left.type !== "empty") cells[0].push(row.left);
      if (row.right.type !== "empty") cells[1].push(row.right);
    }
  }
  flushHunk();
  return result;
}
