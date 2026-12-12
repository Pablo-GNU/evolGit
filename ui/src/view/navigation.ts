// Next index for ArrowUp/ArrowDown/Home/End without wrapping; undefined means the key is not handled.
export function listNavigation(key: string, current: number, count: number): number | undefined {
  if (count <= 0) return undefined;
  const last = count - 1;
  switch (key) {
    case "ArrowDown": return Math.min(current + 1, last);
    case "ArrowUp": return Math.max(current - 1, 0);
    case "Home": return 0;
    case "End": return last;
    default: return undefined;
  }
}
