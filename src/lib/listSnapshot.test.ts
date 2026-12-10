import { describe, expect, it } from "vitest";
import type { StateSnapshot } from "react-virtuoso";
import type { FolderNode } from "@/types";
import { pickSnapshot, type ListSnapshot } from "./listSnapshot";

const tree: FolderNode = { name: "r", path: "/r", folders: [], files: [] };
const snapshot = { ranges: [], scrollTop: 10 } as unknown as StateSnapshot;
const expanded = ["/r/a"];
const saved: ListSnapshot = { snapshot, tree, expandedFolders: expanded };

describe("pickSnapshot", () => {
  it("совпадение ссылок: снимок возвращается", () => {
    expect(pickSnapshot(saved, tree, expanded)).toBe(snapshot);
  });
  it("нет снимка, другое дерево или другой массив раскрытия: undefined", () => {
    expect(pickSnapshot(null, tree, expanded)).toBeUndefined();
    expect(pickSnapshot(saved, { ...tree }, expanded)).toBeUndefined();
    expect(pickSnapshot(saved, tree, [...expanded])).toBeUndefined();
  });
});
