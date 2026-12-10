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

/** Все `TrackId` файлов дерева. */
export function collectFileIds(tree: FolderNode): Set<TrackId> {
  const ids = new Set<TrackId>();
  const walk = (node: FolderNode) => {
    for (const id of node.files) ids.add(id);
    for (const f of node.folders) walk(f);
  };
  walk(tree);
  return ids;
}

export function findFolder(tree: FolderNode, path: string): FolderNode | undefined {
  if (tree.path === path) return tree;
  for (const child of tree.folders) {
    const found = findFolder(child, path);
    if (found) return found;
  }
}

/** Оставляет в `expanded` только пути папок, существующих в дереве; без изменений возвращает тот же массив. */
export function pruneExpanded(expanded: readonly string[], tree: FolderNode): string[] {
  const paths = new Set<string>();
  const walk = (node: FolderNode) => {
    for (const f of node.folders) {
      paths.add(f.path);
      walk(f);
    }
  };
  walk(tree);
  const kept = expanded.filter((p) => paths.has(p));
  return kept.length === expanded.length ? (expanded as string[]) : kept;
}

/** `TrackId` файлов в порядке отображения (сначала подпапки, затем файлы): для очереди фоновых пиков. */
export function collectFileIdsInOrder(tree: FolderNode): TrackId[] {
  const ids: TrackId[] = [];
  const walk = (node: FolderNode) => {
    for (const f of node.folders) walk(f);
    for (const id of node.files) ids.push(id);
  };
  walk(tree);
  return ids;
}
