import { usePlaylistStore } from "@/store/playlist";
import { useSetStore } from "@/store/set";
import type { Entry, SectionId, TrackId } from "@/types";

/** DEL-03: глубина истории. */
export const HISTORY_LIMIT = 50;

/**
 * Снимок того, что откатывает история (DEL-03): записи плейлиста и секций и название сета.
 * Названия, цвета и сворачивание секций в историю не входят и при откате берутся из текущего состояния.
 */
interface Snapshot {
  setName: string;
  playlist: readonly Entry[];
  sections: Partial<Record<SectionId, readonly Entry[]>>;
}

interface Step {
  id: number;
  snapshot: Snapshot;
}

function read(): Snapshot {
  const { setName, sections } = useSetStore.getState();
  return {
    setName,
    playlist: usePlaylistStore.getState().entries,
    sections: Object.fromEntries(sections.map((s) => [s.id, s.entries])),
  };
}

function sameEntries(a: readonly Entry[] | undefined, b: readonly Entry[] | undefined): boolean {
  if (a === b) return true;
  if (!a || !b || a.length !== b.length) return false;
  return a.every((e, i) => e.entryId === b[i]?.entryId && e.trackId === b[i]?.trackId);
}

function sameSnapshot(a: Snapshot, b: Snapshot): boolean {
  if (a.setName !== b.setName || !sameEntries(a.playlist, b.playlist)) return false;
  const ids = new Set([...Object.keys(a.sections), ...Object.keys(b.sections)] as SectionId[]);
  return [...ids].every((id) => sameEntries(a.sections[id], b.sections[id]));
}

let past: Step[] = [];
let future: Step[] = [];
let current: Snapshot = read();
let nextId = 1;
/** Изменения в одной синхронной задаче (например, PL-08 меняет и сет, и плейлист) — один шаг. */
let coalescing = false;
let applying = false;

function onChange() {
  if (applying) return;
  const next = read();
  if (sameSnapshot(next, current)) {
    current = next;
    return;
  }
  if (!coalescing) {
    past.push({ id: nextId++, snapshot: current });
    if (past.length > HISTORY_LIMIT) past.splice(0, past.length - HISTORY_LIMIT);
    future = [];
    coalescing = true;
    queueMicrotask(() => {
      coalescing = false;
    });
  }
  current = next;
}

function apply(snapshot: Snapshot) {
  applying = true;
  try {
    useSetStore.setState((s) => ({
      setName: snapshot.setName,
      sections: s.sections.map((x) => {
        const entries = snapshot.sections[x.id];
        return entries === undefined || sameEntries(entries, x.entries) ? x : { ...x, entries: [...entries] };
      }),
    }));
    usePlaylistStore.setState({ entries: [...snapshot.playlist] });
  } finally {
    applying = false;
  }
  current = read();
  coalescing = false;
}

/**
 * Подписка на сторы сета и плейлиста: каждое изменение записей или названия сета становится шагом истории.
 * Возвращает отписку.
 */
export function startHistory(): () => void {
  current = read();
  const unsubs = [useSetStore.subscribe(onChange), usePlaylistStore.subscribe(onChange)];
  return () => unsubs.forEach((u) => u());
}

/** KEY-03: отменить последний шаг. `false` — отменять нечего. */
export function undo(): boolean {
  const step = past.pop();
  if (!step) return false;
  future.push({ id: step.id, snapshot: current });
  apply(step.snapshot);
  return true;
}

/** KEY-03: повторить отменённый шаг. `false` — повторять нечего. */
export function redo(): boolean {
  const step = future.pop();
  if (!step) return false;
  past.push({ id: step.id, snapshot: current });
  apply(step.snapshot);
  return true;
}

/** Id последнего шага (для «Отменить» в уведомлении, DEL-02); `null` — история пуста. */
export function lastStepId(): number | null {
  return past.at(-1)?.id ?? null;
}

/** Очистить историю (загрузка сессии): текущее состояние становится исходным. */
export function clearHistory(): void {
  past = [];
  future = [];
  current = read();
  coalescing = false;
}

/** Ссылается ли на трек какой-либо шаг истории: такие треки нельзя убирать из реестра. */
export function historyReferences(id: TrackId): boolean {
  const has = (s: Snapshot) =>
    s.playlist.some((e) => e.trackId === id) || Object.values(s.sections).some((list) => list?.some((e) => e.trackId === id));
  return past.some((step) => has(step.snapshot)) || future.some((step) => has(step.snapshot));
}
