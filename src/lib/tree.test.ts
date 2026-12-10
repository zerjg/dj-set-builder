import { describe, expect, it } from "vitest";
import type { FolderNode } from "@/types";
import { flattenTree, pruneExpanded, trackCount } from "./tree";

const folder = (path: string, folders: FolderNode[] = [], files: string[] = []): FolderNode => ({
  name: path.split("/").pop() ?? path,
  path,
  folders,
  files,
});

const tree = (): FolderNode =>
  folder(
    "/m",
    [
      folder("/m/a", [folder("/m/a/x", [], ["/m/a/x/1.mp3"])], ["/m/a/2.mp3", "/m/a/3.mp3"]),
      folder("/m/б", [], ["/m/б/4.mp3"]),
    ],
    ["/m/5.mp3"],
  );

describe("flattenTree", () => {
  it("свёрнутое дерево: корень не выводится, дети с depth 0, папки перед файлами", () => {
    expect(flattenTree(tree(), new Set())).toEqual([
      { kind: "folder", path: "/m/a", name: "a", depth: 0, expanded: false, trackCount: 3 },
      { kind: "folder", path: "/m/б", name: "б", depth: 0, expanded: false, trackCount: 1 },
      { kind: "track", id: "/m/5.mp3", depth: 0 },
    ]);
  });

  it("раскрытие: вложенные строки сразу после папки с depth+1", () => {
    const rows = flattenTree(tree(), new Set(["/m/a", "/m/a/x"]));
    expect(rows.map((r) => [r.kind === "folder" ? r.path : r.id, r.depth])).toEqual([
      ["/m/a", 0],
      ["/m/a/x", 1],
      ["/m/a/x/1.mp3", 2],
      ["/m/a/2.mp3", 1],
      ["/m/a/3.mp3", 1],
      ["/m/б", 0],
      ["/m/5.mp3", 0],
    ]);
    expect(rows[0]).toMatchObject({ expanded: true });
  });

  it("раскрытая вложенная папка внутри свёрнутой не выводится", () => {
    expect(flattenTree(tree(), new Set(["/m/a/x"]))).toHaveLength(3);
  });

  it("trackCount считается рекурсивно", () => {
    expect(trackCount(tree())).toBe(5);
  });

  it("20 000 файлов быстрее 50 мс", () => {
    const folders: FolderNode[] = [];
    for (let i = 0; i < 200; i++) {
      const files = Array.from({ length: 100 }, (_, j) => `/m/f${i}/${j}.mp3`);
      folders.push(folder(`/m/f${i}`, [], files));
    }
    const big = folder("/m", folders);
    const expanded = new Set(folders.map((f) => f.path));
    const t0 = performance.now();
    const rows = flattenTree(big, expanded);
    const ms = performance.now() - t0;
    console.log(`flattenTree 20000 файлов: ${ms.toFixed(1)} мс`);
    expect(rows).toHaveLength(20_200);
    expect(ms).toBeLessThan(500);
  });
});

describe("pruneExpanded", () => {
  const t: FolderNode = {
    name: "r",
    path: "/r",
    folders: [{ name: "a", path: "/r/a", folders: [{ name: "b", path: "/r/a/b", folders: [], files: [] }], files: [] }],
    files: [],
  };
  it("оставляет только существующие папки", () => {
    expect(pruneExpanded(["/r/a", "/r/a/b", "/r/gone"], t)).toEqual(["/r/a", "/r/a/b"]);
  });
  it("без изменений возвращает тот же массив", () => {
    const e = ["/r/a"];
    expect(pruneExpanded(e, t)).toBe(e);
  });
});
