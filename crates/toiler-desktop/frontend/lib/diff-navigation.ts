export interface DiffNavigationRow {
  top: number;
  bottom: number;
  removed: boolean;
  added: boolean;
}

// 用渲染坐标而不是文件行号：两侧换行、补丁省略的行和区块标题都会改变位置。
export function findDiffNavigationRow(rows: DiffNavigationRow[], offset: number): number {
  let low = 0;
  let high = rows.length;
  while (low < high) {
    const middle = Math.floor((low + high) / 2);
    if (rows[middle].bottom <= offset) low = middle + 1;
    else high = middle;
  }
  const next = rows[low];
  const prev = rows[low - 1];
  if (prev && (!next || offset - prev.bottom < next.top - offset)) return low - 1;
  return next ? low : -1;
}

export function diffNavigationScrollTop(row: DiffNavigationRow, contentHeight: number, viewportHeight: number): number {
  return Math.max(0, Math.min(contentHeight - viewportHeight, (row.top + row.bottom - viewportHeight) / 2));
}

export function resolveDiffNavigationViewport(contentHeight: number, trackHeight: number, scrollTop: number) {
  const maxScroll = Math.max(0, contentHeight - trackHeight);
  const height = maxScroll > 0 ? Math.min(trackHeight, Math.max(2, trackHeight ** 2 / contentHeight)) : trackHeight;
  const travel = trackHeight - height;
  // 短滑块有最小高度：按实际可移动距离换算，拖到底才与正文底部对齐。
  return {
    height,
    top: maxScroll > 0 ? Math.min(1, Math.max(0, scrollTop / maxScroll)) * travel : 0,
    scrollTopAt(thumbTop: number) {
      return travel > 0 ? Math.min(1, Math.max(0, thumbTop / travel)) * maxScroll : 0;
    },
  };
}

export function diffNavigationMarks(rows: DiffNavigationRow[], side: "removed" | "added", contentHeight: number, trackHeight: number) {
  const marks: { start: number; end: number }[] = [];
  if (contentHeight <= 0 || trackHeight <= 0) return marks;
  const scale = trackHeight / contentHeight;
  for (const row of rows) {
    if (!row[side]) continue;
    // 短改动至少显示两个像素；放大的标记仍留在轨道内。
    const height = Math.min(trackHeight, Math.max(2, (row.bottom - row.top) * scale));
    const start = Math.min(trackHeight - height, Math.max(0, (row.top + row.bottom) * scale / 2 - height / 2));
    const end = start + height;
    const previous = marks[marks.length - 1];
    if (previous && start <= previous.end) previous.end = Math.max(previous.end, end);
    else marks.push({ start, end });
  }
  return marks;
}
