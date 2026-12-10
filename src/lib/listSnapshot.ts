import type { StateSnapshot } from "react-virtuoso";
import type { FolderNode } from "@/types";

/** Снимок списка Virtuoso вместе с данными, для которых он снят (сравниваются по ссылке). */
export interface ListSnapshot {
  snapshot: StateSnapshot;
  tree: FolderNode | null;
  expandedFolders: readonly string[];
}

/**
 * Снимок пригоден только если дерево и раскрытые папки не менялись с момента съёмки:
 * иначе позиции и измеренные высоты строк не соответствуют списку.
 */
export function pickSnapshot(
  saved: ListSnapshot | null,
  tree: FolderNode | null,
  expandedFolders: readonly string[],
): StateSnapshot | undefined {
  if (saved === null || saved.tree !== tree || saved.expandedFolders !== expandedFolders) return undefined;
  return saved.snapshot;
}
