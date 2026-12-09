/** The order of a pane's tabs, by id, and which one is showing. */
export interface TabOrder {
  readonly ids: readonly string[];
  readonly active: string;
}

/** The most tabs a pane holds. */
export const TAB_LIMIT = 64;

export function singleTab(id: string): TabOrder {
  return { ids: [id], active: id };
}

export const canAddTab = (order: TabOrder) => order.ids.length < TAB_LIMIT;

/**
 * Adds tab `id` after `after` (the active tab by default) and shows it,
 * unless `activate` is false. A full pane, or an id it already has, is left
 * as it was.
 */
export function addTab(
  order: TabOrder,
  id: string,
  options: { after?: string; at?: number; activate?: boolean } = {},
): TabOrder {
  if (!canAddTab(order) || order.ids.includes(id)) {
    return order;
  }
  const afterIndex = order.ids.indexOf(options.after ?? order.active);
  const index =
    options.at !== undefined
      ? Math.max(0, Math.min(order.ids.length, options.at))
      : afterIndex === -1
        ? order.ids.length
        : afterIndex + 1;
  const ids = [...order.ids.slice(0, index), id, ...order.ids.slice(index)];
  return { ids, active: options.activate === false ? order.active : id };
}

/**
 * Closes tab `id`. Closing the tab showing shows the one to its right, or
 * else the one to its left. The last tab can't be closed: that gives null.
 */
export function closeTab(order: TabOrder, id: string): TabOrder | null {
  const index = order.ids.indexOf(id);
  if (index === -1) {
    return order;
  }
  if (order.ids.length === 1) {
    return null;
  }
  const ids = order.ids.filter((each) => each !== id);
  if (order.active !== id) {
    return { ids, active: order.active };
  }
  return { ids, active: ids[Math.min(index, ids.length - 1)] ?? ids[0] ?? order.active };
}

export function activateTab(order: TabOrder, id: string): TabOrder {
  return order.ids.includes(id) && order.active !== id ? { ...order, active: id } : order;
}

/** The next (1) or previous (-1) tab, wrapping around at the ends. */
export function cycleTab(order: TabOrder, step: 1 | -1): TabOrder {
  const index = order.ids.indexOf(order.active);
  const next = order.ids[(index + step + order.ids.length) % order.ids.length];
  return next === undefined ? order : activateTab(order, next);
}

/** Moves tab `id` to position `to`, clamped to the strip. */
export function moveTab(order: TabOrder, id: string, to: number): TabOrder {
  const from = order.ids.indexOf(id);
  if (from === -1) {
    return order;
  }
  const target = Math.max(0, Math.min(order.ids.length - 1, to));
  if (target === from) {
    return order;
  }
  const ids = order.ids.filter((each) => each !== id);
  ids.splice(target, 0, id);
  return { ...order, ids };
}

/** Closes every tab but `keep`, which is shown. */
export function closeOtherTabs(order: TabOrder, keep: string): TabOrder {
  return order.ids.includes(keep) ? { ids: [keep], active: keep } : order;
}

/** The tab ids among `ids` that `closeOtherTabs` would close. */
export const otherTabs = (order: TabOrder, keep: string) => order.ids.filter((id) => id !== keep);
