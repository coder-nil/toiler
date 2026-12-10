"use client";

import { useLayoutEffect, useRef, useState, type PointerEvent, type RefObject } from "react";
import { useI18n } from "@/hooks/useI18n";
import { diffNavigationMarks, diffNavigationScrollTop, findDiffNavigationRow, resolveDiffNavigationViewport, type DiffNavigationRow } from "@/lib/diff-navigation";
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

export function WorkspaceDiffNavigation({ scroller, table, controls, beforeLabel, afterLabel, patchText }: {
  scroller: RefObject<HTMLDivElement | null>;
  table: RefObject<HTMLTableElement | null>;
  controls: string;
  beforeLabel: string;
  afterLabel: string;
  patchText: string | undefined;
}) {
  const { t } = useI18n();
  const [layout, setLayout] = useState<NavigationLayout | null>(null);
  const [viewport, setViewport] = useState({ top: 0, index: 0 });
  const [dragging, setDragging] = useState(false);
  const thumbElement = useRef<HTMLSpanElement>(null);
  const drag = useRef<{ pointerId: number; startY: number; grabOffset: number } | null>(null);
  const ignoreClick = useRef(false);
  const jump = useRef<{ element: HTMLTableRowElement; index: number; top: number; highlight: Animation[] } | null>(null);

  function clearJump() {
    jump.current?.highlight.forEach((animation) => animation.cancel());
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
    // 补丁可能换了行号或增删标记但高度不变，不能只靠 ResizeObserver。
  }, [scroller, table, patchText]);

  if (!layout) return null;
  const { rows, height, contentHeight } = layout;
  const index = Math.min(rows.length - 1, Math.max(0, viewport.index));
  const { oldLine, newLine } = rows[index].element.dataset;
  const lineText = oldLine && newLine ? t("gitWorkspace.diffNavigationBothLines", { beforeLabel, oldLine, afterLabel, newLine }) :
    t("gitWorkspace.diffNavigationSingleLine", { source: oldLine ? beforeLabel : afterLabel, line: oldLine ?? newLine ?? "" });

  function goTo(index: number) {
    const scroll = scroller.current;
    if (!scroll) return;
    index = Math.max(0, Math.min(index, rows.length - 1));
    const row = rows[index];
    clearJump();
    row.element.setAttribute("data-diff-target", "");
    scroll.scrollTop = diffNavigationScrollTop(row, contentHeight, height);
    // 只淡出标识线，保留定位行作为键盘继续逐行导航的起点。
    const duration = window.matchMedia("(prefers-reduced-motion: reduce)").matches ? 0 : 450;
    const highlight = Array.from(row.element.querySelectorAll("td[data-type]"), (cell) => cell.animate([
      { boxShadow: "inset 0 1px var(--accent), inset 0 -1px var(--accent)" },
      { boxShadow: "inset 0 1px transparent, inset 0 -1px transparent" },
    ], { delay: 750, duration, easing: "ease-out", fill: "backwards" }));
    jump.current = { element: row.element, index, top: scroll.scrollTop, highlight };
    setViewport({ top: jump.current.top, index });
  }

  const thumb = resolveDiffNavigationViewport(contentHeight, height, viewport.top);

  function moveThumb(event: PointerEvent<HTMLDivElement>) {
    const pressed = drag.current;
    const scroll = scroller.current;
    if (!pressed || pressed.pointerId !== event.pointerId || !scroll) return;
    if (!ignoreClick.current) {
      // 微小的鼠标抖动仍按点击处理，真正拖动后不再触发跳行。
      if (Math.abs(event.clientY - pressed.startY) < 3) return;
      ignoreClick.current = true;
      clearJump();
    }
    const railTop = event.currentTarget.getBoundingClientRect().top;
    scroll.scrollTop = thumb.scrollTopAt(event.clientY - railTop - pressed.grabOffset);
  }

  function stopDragging(pointerId: number) {
    if (drag.current?.pointerId !== pointerId) return;
    drag.current = null;
    setDragging(false);
  }

  return <div className={styles.diffNavigation} style={{ left: layout.left, top: layout.top, height }} data-dragging={dragging || undefined}
    role="slider" tabIndex={0} aria-label={t("gitWorkspace.diffNavigation")} aria-controls={controls}
    aria-orientation="vertical" aria-valuemin={1} aria-valuemax={rows.length} aria-valuenow={index + 1} aria-valuetext={lineText}
    title={t("gitWorkspace.diffNavigation")}
    onPointerDown={(event) => {
      if (event.button !== 0 || !event.isPrimary) return;
      ignoreClick.current = false;
      const element = thumbElement.current;
      if (!element || event.target !== element) return;
      drag.current = {
        pointerId: event.pointerId, startY: event.clientY,
        grabOffset: event.clientY - element.getBoundingClientRect().top,
      };
      event.currentTarget.setPointerCapture(event.pointerId);
      setDragging(true);
    }}
    onPointerMove={moveThumb}
    onPointerUp={(event) => {
      moveThumb(event);
      stopDragging(event.pointerId);
    }}
    onPointerCancel={(event) => stopDragging(event.pointerId)}
    onLostPointerCapture={(event) => stopDragging(event.pointerId)}
    onClick={(event) => {
      if (ignoreClick.current) {
        ignoreClick.current = false;
        return;
      }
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
    {thumb.height < height && <span ref={thumbElement} className={styles.diffNavigationViewport} aria-hidden="true"
      style={{ top: thumb.top, height: thumb.height }} />}
    <svg viewBox={`0 0 24 ${height}`} preserveAspectRatio="none" aria-hidden="true">
      {layout.removed.map(({ start, end }) => <rect key={start} className={styles.diffNavigationRemoved} x={3} y={start} width={8} height={end - start} />)}
      {layout.added.map(({ start, end }) => <rect key={start} className={styles.diffNavigationAdded} x={13} y={start} width={8} height={end - start} />)}
    </svg>
  </div>;
}
