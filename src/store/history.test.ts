import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { performDrop } from "@/components/DragDrop/performDrop";
import { clearHistory, HISTORY_LIMIT, historyReferences, lastStepId, redo, startHistory, undo } from "./history";
import { usePlaylistStore } from "./playlist";
import { createDefaultSections, useSetStore } from "./set";

const playlistIds = () => usePlaylistStore.getState().entries.map((e) => e.trackId);
const sectionIds = (i: number) => useSetStore.getState().sections[i]?.entries.map((e) => e.trackId);
/** Следующий шаг истории начинается в новой задаче: изменения одной синхронной задачи объединяются. */
const tick = () => Promise.resolve();

let stop: () => void;
beforeEach(() => {
  usePlaylistStore.setState({ entries: [], highlighted: null });
  useSetStore.setState({ setName: "Сет", sections: createDefaultSections() });
  clearHistory();
  stop = startHistory();
});
afterEach(() => stop());

describe("история (DEL-03)", () => {
  it("отмена и повтор добавления, перемещения и удаления", async () => {
    usePlaylistStore.getState().add(["а", "б"]);
    await tick();
    useSetStore.getState().insertTracks("opening", ["а"]);
    await tick();
    const entry = useSetStore.getState().sections[1]?.entries[0];
    if (!entry) throw new Error("нет записи");
    useSetStore.getState().moveEntry(entry.entryId, "peak");
    await tick();
    useSetStore.getState().removeEntry(entry.entryId);
    await tick();
    expect(sectionIds(4)).toEqual([]);

    expect(undo()).toBe(true);
    expect(sectionIds(4)).toEqual(["а"]);
    expect(useSetStore.getState().sections[4]?.entries[0]?.entryId).toBe(entry.entryId);
    expect(undo()).toBe(true);
    expect(sectionIds(1)).toEqual(["а"]);
    expect(sectionIds(4)).toEqual([]);
    expect(undo()).toBe(true);
    expect(sectionIds(1)).toEqual([]);
    expect(undo()).toBe(true);
    expect(playlistIds()).toEqual([]);
    expect(undo()).toBe(false);

    expect(redo()).toBe(true);
    expect(playlistIds()).toEqual(["а", "б"]);
    expect(redo()).toBe(true);
    expect(sectionIds(1)).toEqual(["а"]);
  });

  it("переименование сета — шаг истории", async () => {
    useSetStore.getState().setSetName("Новый");
    await tick();
    undo();
    expect(useSetStore.getState().setName).toBe("Сет");
    redo();
    expect(useSetStore.getState().setName).toBe("Новый");
  });

  it("перенос из сета в плейлист (PL-08) — один шаг", async () => {
    useSetStore.getState().insertTracks("peak", ["а"]);
    await tick();
    const entry = useSetStore.getState().sections[4]?.entries[0];
    if (!entry) throw new Error("нет записи");
    performDrop({ kind: "set", ids: ["а"], entryId: entry.entryId, label: "а" }, { kind: "playlist" });
    await tick();
    expect(playlistIds()).toEqual(["а"]);
    undo();
    expect(playlistIds()).toEqual([]);
    expect(sectionIds(4)).toEqual(["а"]);
  });

  it("новое действие очищает повтор", async () => {
    usePlaylistStore.getState().add(["а"]);
    await tick();
    undo();
    usePlaylistStore.getState().add(["б"]);
    await tick();
    expect(redo()).toBe(false);
    expect(playlistIds()).toEqual(["б"]);
  });

  it("хранит не больше 50 шагов", async () => {
    for (let i = 0; i < HISTORY_LIMIT + 5; i++) {
      usePlaylistStore.getState().add([`t${i}`]);
      await tick();
    }
    let n = 0;
    while (undo()) n++;
    expect(n).toBe(HISTORY_LIMIT);
    expect(playlistIds()).toEqual(["t0", "t1", "t2", "t3", "t4"]);
  });

  it("сворачивание, названия и цвета секций не попадают в историю и не откатываются", async () => {
    useSetStore.getState().insertTracks("opening", ["а"]);
    await tick();
    const before = lastStepId();
    useSetStore.getState().toggleSectionCollapsed("opening");
    useSetStore.getState().renameSection("opening", "Начало");
    useSetStore.getState().setSectionColor("opening", "#112233");
    await tick();
    expect(lastStepId()).toBe(before);
    undo();
    const section = useSetStore.getState().sections[1];
    expect(section?.entries).toEqual([]);
    expect(section?.collapsed).toBe(true);
    expect(section?.name).toBe("Начало");
    expect(section?.color).toBe("#112233");
  });

  it("clearHistory делает текущее состояние исходным; ссылки истории на треки", async () => {
    usePlaylistStore.getState().add(["а"]);
    await tick();
    usePlaylistStore.getState().remove(usePlaylistStore.getState().entries[0]?.entryId ?? "");
    await tick();
    expect(historyReferences("а")).toBe(true);
    expect(historyReferences("б")).toBe(false);
    clearHistory();
    expect(historyReferences("а")).toBe(false);
    expect(undo()).toBe(false);
  });
});
