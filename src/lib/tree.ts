import type { FolderNode, TrackId } from "@/types";

export type Row =
  | { kind: "folder"; path: string; name: string; depth: number; expanded: boolean; trackCount: number }
  | { kind: "track"; id: TrackId; depth: number };

// Дерево заменяется целиком при каждом изменении, поэтому кэш по узлу не устаревает.
const countCache = new WeakMap<FolderNode, number>();

/** Число треков в папке рекурсивно; считается один раз на узел. */
export function trackCount(node: FolderNode): number {
  const cached = countCache.get(node);
  if (cached !== undefined) return cached;
  let n = node.files.length;
  for (const f of node.folders) n += trackCount(f);
  countCache.set(node, n);
  return n;
}

/**
 * Плоский список видимых строк для виртуализации. Корень сам строкой не выводится —
 * его дети идут с depth 0. Порядок берётся из дерева как есть (сортирует Rust).
 */
export function flattenTree(tree: FolderNode, expanded: ReadonlySet<string>): Row[] {
  const rows: Row[] = [];
  const walk = (node: FolderNode, depth: number) => {
    for (const f of node.folders) {
      const isOpen = expanded.has(f.path);
      rows.push({ kind: "folder", path: f.path, name: f.name, depth, expanded: isOpen, trackCount: trackCount(f) });
      if (isOpen) walk(f, depth + 1);
    }
    for (const id of node.files) rows.push({ kind: "track", id, depth });
  };
  walk(tree, 0);
  return rows;
}
