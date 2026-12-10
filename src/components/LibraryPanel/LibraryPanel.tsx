import { DragHandle } from "@/components/DragDrop/DragDrop";
import { trackDisplayName } from "@/lib/trackDisplay";
import { collectFileIdsInOrder } from "@/lib/tree";
import type { FolderNode } from "@/types";
import { memo, useLayoutEffect, useMemo, useRef, useState } from "react";
import { Virtuoso, type StateSnapshot, type VirtuosoHandle } from "react-virtuoso";
import { CollapsiblePanel } from "@/components/CollapsiblePanel";
import { ChevronDownIcon, ChevronRightIcon, FolderIcon, FolderOpenIcon, RefreshIcon } from "@/components/icons";
import { WaveformWidthProvider } from "@/components/WaveformWidthProvider";
import { TrackRow } from "@/components/TrackRow";
import { pickSnapshot } from "@/lib/listSnapshot";
import { flattenTree, type Row } from "@/lib/tree";
import { SUBSCRIBE_ERROR, useLibraryStore } from "@/store/library";
import { useTracksStore } from "@/store/tracks";
import { useUiStore } from "@/store/ui";

const INDENT_STEP = 16;
const FOLDER_ROW_HEIGHT = 28;

const HEADER_BTN =
  "flex h-6 w-6 cursor-pointer items-center justify-center rounded text-muted hover:bg-panel-2 hover:text-text disabled:cursor-default disabled:opacity-40 disabled:hover:bg-transparent disabled:hover:text-muted";
const PRIMARY_BTN_SM =
  "cursor-pointer rounded border border-border px-2 py-1 text-text hover:border-accent disabled:cursor-default disabled:opacity-40 disabled:hover:border-border";
const PRIMARY_BTN = "cursor-pointer rounded border border-border bg-panel-2 px-3 py-1.5 text-sm text-text hover:border-accent disabled:cursor-default disabled:opacity-40 disabled:hover:border-border";

const FolderRow = memo(function FolderRow({
  row,
  onToggle,
}: {
  row: Extract<Row, { kind: "folder" }>;
  onToggle: (path: string) => void;
}) {
  const tree = useLibraryStore((s) => s.tree);
  const find = (node: FolderNode): FolderNode | undefined => node.path === row.path ? node : node.folders.map(find).find(Boolean);
  const folder = tree ? find(tree) : undefined;
  const Chevron = row.expanded ? ChevronDownIcon : ChevronRightIcon;
  const Folder = row.expanded ? FolderOpenIcon : FolderIcon;
  return (
    <div className="flex items-center" style={{ paddingLeft: 8 + row.depth * INDENT_STEP }}>
    <div className="w-5 shrink-0"><DragHandle data={{ kind: "library", ids: folder ? collectFileIdsInOrder(folder) : [], label: row.name }}><span aria-hidden="true">⠿</span><span className="sr-only">Перетащить папку</span></DragHandle></div>
    <button
      type="button"
      aria-expanded={row.expanded}
      title={row.path}
      onClick={() => onToggle(row.path)}
      className="flex w-full cursor-pointer items-center gap-1.5 pr-2 text-left text-sm hover:bg-panel-2"
      style={{ height: FOLDER_ROW_HEIGHT }}
    >
      <Chevron className="h-3.5 w-3.5 shrink-0 text-muted" />
      <Folder className="h-4 w-4 shrink-0 text-muted" />
      <span className="min-w-0 flex-1 truncate">{row.name}</span>
      <span className="shrink-0 text-xs tabular-nums text-muted">{row.trackCount}</span>
    </button></div>
  );
});

function LibraryTrackRow({ id, depth }: { id: string; depth: number }) {
  const track = useTracksStore((s) => s.tracks[id]);
  // Под шеврон и иконку папки родителя: трек выровнен с её именем.
  return <TrackRow id={id} track={track} indent={depth * INDENT_STEP + 20} dragData={{ kind: "library", ids: [id], label: trackDisplayName(track, id) }} />;
}

function Tree() {
  const tree = useLibraryStore((s) => s.tree);
  const expandedFolders = useLibraryStore((s) => s.expandedFolders);
  const toggleFolder = useLibraryStore((s) => s.toggleFolder);
  const expanded = useMemo(() => new Set(expandedFolders), [expandedFolders]);
  const rows = useMemo(() => (tree ? flattenTree(tree, expanded) : []), [tree, expanded]);
  const ref = useRef<VirtuosoHandle>(null);
  // Снимок читается один раз при монтировании (после сворачивания панели список строится заново).
  // Снимок применяется, только если дерево и раскрытие те же (по ссылке), что при съёмке.
  const [initialState] = useState(() => {
    const st = useLibraryStore.getState();
    return pickSnapshot(st.listState, st.tree, st.expandedFolders);
  });

  // Перед размонтированием (панель свёрнута) сохраняем позицию прокрутки и измеренные размеры.
  // Cleanup layout-эффекта родителя выполняется раньше, чем сбрасывается ref Virtuoso.
  useLayoutEffect(
    () => () => {
      const { tree: savedTree, expandedFolders: savedExpanded } = useLibraryStore.getState();
      ref.current?.getState((snapshot: StateSnapshot) =>
        useLibraryStore.getState().setListState({ snapshot, tree: savedTree, expandedFolders: savedExpanded }),
      );
    },
    [],
  );

  return (
    <WaveformWidthProvider className="h-full">
    <Virtuoso
      ref={ref}
      restoreStateFrom={initialState}
      data={rows}
      style={{ height: "100%" }}
      computeItemKey={(_, row) => (row.kind === "folder" ? `f:${row.path}` : `t:${row.id}`)}
      itemContent={(_, row) =>
        row.kind === "folder" ? (
          <FolderRow row={row} onToggle={toggleFolder} />
        ) : (
          <LibraryTrackRow id={row.id} depth={row.depth} />
        )
      }
    />
    </WaveformWidthProvider>
  );
}

export function LibraryPanel() {
  const collapsed = useUiStore((s) => s.libraryPanelCollapsed);
  const toggle = useUiStore((s) => s.toggleLibraryPanel);
  const root = useLibraryStore((s) => s.root);
  const tree = useLibraryStore((s) => s.tree);
  const status = useLibraryStore((s) => s.status);
  const error = useLibraryStore((s) => s.error);
  const chooseRoot = useLibraryStore((s) => s.chooseRoot);
  const rescan = useLibraryStore((s) => s.rescan);
  const rootAvailable = useLibraryStore((s) => s.rootAvailable);
  const dismissError = useLibraryStore((s) => s.dismissError);
  const picking = useLibraryStore((s) => s.picking);

  const scanning = status === "scanning";
  const run = (p: Promise<void>) => {
    p.catch((e: unknown) => console.error(e));
  };

  const headerActions = (
    <>
      {root !== null && (
        <>
          <button
            type="button"
            onClick={() => run(chooseRoot())}
            disabled={picking}
            aria-label="Сменить папку"
            title="Сменить папку"
            className={HEADER_BTN}
          >
            <FolderOpenIcon />
          </button>
          <button
            type="button"
            onClick={() => run(rescan())}
            disabled={picking}
            aria-label="Пересканировать"
            title="Пересканировать"
            className={HEADER_BTN}
          >
            <RefreshIcon />
          </button>
        </>
      )}
    </>
  );

  const hasLibrary = tree !== null;
  let body;
  if (status === "error" && !hasLibrary) {
    body = (
      <div role="alert" className="flex flex-col items-center gap-3 p-4 text-center text-sm">
        <p className="text-text">{error}</p>
        {error === SUBSCRIBE_ERROR ? (
          <button type="button" disabled={picking} onClick={() => run(rescan())} className={PRIMARY_BTN}>
            Повторить
          </button>
        ) : (
          <button type="button" disabled={picking} onClick={() => run(chooseRoot())} className={PRIMARY_BTN}>
            Выбрать другую папку
          </button>
        )}
      </div>
    );
  } else if (!hasLibrary && scanning) {
    body = (
      <p role="status" className="p-4 text-center text-sm text-muted">
        Сканирование…
      </p>
    );
  } else if (!hasLibrary) {
    body = (
      <div className="flex flex-col items-center gap-3 p-4">
        {error !== null && (
          <p role="alert" className="text-center text-sm text-text">
            {error}
          </p>
        )}
        <button type="button" disabled={picking} onClick={() => run(chooseRoot())} className={PRIMARY_BTN}>
          Выбрать папку с музыкой
        </button>
      </div>
    );
  } else if (tree.folders.length === 0 && tree.files.length === 0) {
    body = <p className="p-4 text-center text-sm text-muted">В папке нет поддерживаемых аудиофайлов</p>;
  } else if (!collapsed) {
    // Свёрнутая панель: список не рендерим (display:none ломает Virtuoso), состояние сохранено в сторе.
    body = <Tree />;
  }

  // Плашка ошибки поверх существующей библиотеки или после сбоя диалога (LIB-06).
  // Без библиотеки текст ошибки показан на экране выбора папки.
  const bannerError = status !== "error" && error !== null && hasLibrary;

  return (
    <CollapsiblePanel title="Библиотека" side="right" collapsed={collapsed} onToggle={toggle} headerActions={headerActions}>
      <div className="flex h-full flex-col">
        {root !== null && (
          <div className="shrink-0 truncate border-b border-border px-3 py-1 text-xs text-muted" title={root}>
            {root}
          </div>
        )}
        {!rootAvailable && (
          <div role="alert" className="flex shrink-0 flex-col gap-2 border-b border-border bg-panel-2 px-3 py-2 text-xs">
            <p className="text-text">Папка недоступна</p>
            <div className="flex gap-2">
              <button type="button" disabled={picking} onClick={() => run(rescan())} className={PRIMARY_BTN_SM}>
                Повторить
              </button>
              <button type="button" disabled={picking} onClick={() => run(chooseRoot())} className={PRIMARY_BTN_SM}>
                Выбрать другую папку
              </button>
            </div>
          </div>
        )}
        {bannerError && (
          <div
            role="alert"
            className="flex shrink-0 items-start gap-2 border-b border-border bg-panel-2 px-3 py-1.5 text-xs text-text"
          >
            <p className="min-w-0 flex-1">{error}</p>
            <button
              type="button"
              onClick={dismissError}
              aria-label="Скрыть"
              title="Скрыть"
              className="shrink-0 cursor-pointer text-muted hover:text-text"
            >
              ×
            </button>
          </div>
        )}
        {scanning && hasLibrary && (
          <p role="status" className="shrink-0 px-3 py-1 text-xs text-muted">
            Сканирование…
          </p>
        )}
        <div className={`min-h-0 flex-1 ${rootAvailable ? "" : "opacity-50"}`}>{body}</div>
      </div>
    </CollapsiblePanel>
  );
}
