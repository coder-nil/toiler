"use client";

import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { useI18n } from "@/hooks/useI18n";
import { diffNavigationMarks, diffNavigationScrollTop, findDiffNavigationRow, type DiffNavigationRow } from "@/lib/diff-navigation";
import styles from "./GitWorkspace.module.css";

type MeasuredRow = DiffNavigationRow & { element: HTMLTableRowElement };

interface NavigationLayout {
  rows: MeasuredRow[];
  left: number;
  top: number;
  height: number;
  contentHeight: number;
  removed: ReturnType<typeof diffNavigationMarks>;
  added: ReturnType<typeof diffNavigationMarks>;
}

export function WorkspaceDiffNavigation({ scroller, table, controls }: {
  scroller: RefObject<HTMLDivElement | null>;
  table: RefObject<HTMLTableElement | null>;
  controls: string;
}) {
  const { t } = useI18n();
  const [layout, setLayout] = useState<NavigationLayout | null>(null);
  const [viewport, setViewport] = useState({ top: 0, index: 0 });
  const jump = useRef<{ element: HTMLTableRowElement; index: number; top: number } | null>(null);

  function clearJump() {
    jump.current?.element.removeAttribute("data-diff-target");
    jump.current = null;
  }

  useLayoutEffect(() => {
    const scroll = scroller.current;
    const patch = table.current;
    const gutter = patch?.tHead?.rows[0]?.cells[1];
    if (!scroll || !patch || !gutter) return;
    let measured: NavigationLayout | null = null;

    function syncViewport() {
      if (!scroll || !measured) return;
      const top = Math.max(0, scroll.scrollTop);
      if (jump.current && Math.abs(top - jump.current.top) > 1) clearJump();
      const index = jump.current?.index ?? findDiffNavigationRow(measured.rows, top + measured.height / 2);
      setViewport({ top, index });
    }

    const measure = () => {
      const header = gutter.getBoundingClientRect();
      const tableBox = patch.getBoundingClientRect();
      const height = scroll.clientHeight - header.height;
      const contentHeight = tableBox.height - header.height;
      if (height <= 0 || contentHeight <= 0) {
        measured = null;
        setLayout(null);
        return;
      }
      // 表头会吸顶，行在文档中的位置要以表格顶边为基准，不能以当前表头位置为基准。
      const origin = tableBox.top + header.height;
      const rows = Array.from(patch.querySelectorAll<HTMLTableRowElement>("tr[data-diff-line]"), (element) => {
        const { top, bottom } = element.getBoundingClientRect();
        return {
          element, top: top - origin, bottom: bottom - origin,
          removed: element.cells[0].dataset.type === "removed", added: element.cells[2].dataset.type === "added",
        };
      });
      measured = rows.length ? {
        rows, left: header.left - scroll.getBoundingClientRect().left, top: header.height, height, contentHeight,
        removed: diffNavigationMarks(rows, "removed", contentHeight, height),
        added: diffNavigationMarks(rows, "added", contentHeight, height),
      } : null;
      setLayout(measured);
      syncViewport();
    };

    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(scroll);
    observer.observe(patch);
    scroll.addEventListener("scroll", syncViewport, { passive: true });
    return () => {
      clearJump();
      observer.disconnect();
      scroll.removeEventListener("scroll", syncViewport);
    };
  }, [scroller, table]);

  if (!layout) return null;
  const { rows, height, contentHeight } = layout;
  const index = Math.min(rows.length - 1, Math.max(0, viewport.index));
  const { oldLine, newLine } = rows[index].element.dataset;
  const lineText = oldLine && newLine ? t("gitWorkspace.diffNavigationBothLines", { oldLine, newLine }) :
    oldLine ? t("gitWorkspace.diffNavigationOldLine", { line: oldLine }) : t("gitWorkspace.diffNavigationNewLine", { line: newLine ?? "" });

  function goTo(index: number) {
    const scroll = scroller.current;
    if (!scroll) return;
    index = Math.max(0, Math.min(index, rows.length - 1));
    const row = rows[index];
    clearJump();
    row.element.setAttribute("data-diff-target", "");
    scroll.scrollTop = diffNavigationScrollTop(row, contentHeight, height);
    jump.current = { element: row.element, index, top: scroll.scrollTop };
    setViewport({ top: jump.current.top, index });
  }

  const bandHeight = Math.min(1, height / contentHeight);
  const bandTop = Math.min(1 - bandHeight, viewport.top / contentHeight);
  return <div className={styles.diffNavigation} style={{ left: layout.left, top: layout.top, height }}
    role="slider" tabIndex={0} aria-label={t("gitWorkspace.diffNavigation")} aria-controls={controls}
    aria-orientation="vertical" aria-valuemin={1} aria-valuemax={rows.length} aria-valuenow={index + 1} aria-valuetext={lineText}
    title={t("gitWorkspace.diffNavigation")}
    onClick={(event) => {
      const ratio = (event.clientY - event.currentTarget.getBoundingClientRect().top) / height;
      goTo(findDiffNavigationRow(rows, ratio * contentHeight));
    }}
    onKeyDown={(event) => {
      const current = jump.current?.index ?? index;
      const next = event.key === "ArrowUp" || event.key === "ArrowLeft" ? current - 1 :
        event.key === "ArrowDown" || event.key === "ArrowRight" ? current + 1 :
          event.key === "Home" ? 0 : event.key === "End" ? rows.length - 1 : null;
      if (next === null) return;
      event.preventDefault();
      goTo(next);
    }}>
    {bandHeight < 1 && <span className={styles.diffNavigationViewport} aria-hidden="true"
      style={{ top: `${bandTop * 100}%`, height: `${bandHeight * 100}%` }} />}
    <svg viewBox={`0 0 24 ${height}`} preserveAspectRatio="none" aria-hidden="true">
      {layout.removed.map(({ start, end }) => <rect key={start} className={styles.diffNavigationRemoved} x={3} y={start} width={8} height={end - start} />)}
      {layout.added.map(({ start, end }) => <rect key={start} className={styles.diffNavigationAdded} x={13} y={start} width={8} height={end - start} />)}
    </svg>
  </div>;
}
