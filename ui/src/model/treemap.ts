/** A binary split keeps each rectangle's area proportional to its size.
 * Small entries share a labelled rectangle instead of becoming tiny buttons. */
export interface Tile {
  index: number;
  bytes: number;
  left: number;
  top: number;
  width: number;
  height: number;
}

export function treemap(sizes: number[], total: number): Tile[] {
  if (!total || !sizes.length) return [];
  const parts = sizes.map((bytes, index) => ({ index, bytes })).filter(p => p.bytes > 0);
  const threshold = Math.min(total * .026, parts[0]?.bytes ?? 0);
  const visible = parts.filter(p => p.bytes >= threshold).slice(0, 18);
  const used = visible.reduce((s, p) => s + p.bytes, 0);
  const rest = Math.max(0, total - used);
  if (rest && used < total * .98) visible.push({ index: -1, bytes: rest });
  const result: Tile[] = [];
  function split(items: typeof parts, left: number, top: number, width: number, height: number) {
    if (items.length === 0) return;
    if (items.length === 1) {
      result.push({ ...items[0]!, left, top, width, height });
      return;
    }
    const sum = items.reduce((s, p) => s + p.bytes, 0);
    let end = 1;
    let value = items[0]!.bytes;
    while (end < items.length - 1 && Math.abs(value + items[end]!.bytes - sum / 2) < Math.abs(value - sum / 2)) {
      value += items[end++]!.bytes;
    }
    const fraction = value / sum;
    const a = items.slice(0, end);
    const b = items.slice(end);
    if (width >= height) {
      split(a, left, top, width * fraction, height);
      split(b, left + width * fraction, top, width * (1 - fraction), height);
    } else {
      split(a, left, top, width, height * fraction);
      split(b, left, top + height * fraction, width, height * (1 - fraction));
    }
  }
  split(visible, 0, 0, 100, 100);
  return result;
}
