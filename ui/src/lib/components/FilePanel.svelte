<script lang="ts">
  import { formatDate, formatSize } from "../ipc";
  import type { FileEntry } from "../types";

  interface Props {
    title: string;
    subtitle?: string | null;
    path: string;
    entries: FileEntry[];
    total?: number;
    selected?: FileEntry | null;
    loading?: boolean;
    emptyText?: string;
    onUp: () => void;
    onOpen: (entry: FileEntry) => void;
    onSelect: (entry: FileEntry) => void;
  }

  let {
    title,
    subtitle = null,
    path,
    entries,
    total = 0,
    selected = null,
    loading = false,
    emptyText = "Папка пуста",
    onUp,
    onOpen,
    onSelect,
  }: Props = $props();

  function icon(kind: FileEntry["kind"]): string {
    if (kind === "directory") return "📁";
    if (kind === "symlink") return "🔗";
    return "📄";
  }
</script>

<section class="panel">
  <header class="panel-head">
    <div class="titles">
      <h2>{title}</h2>
      {#if subtitle}
        <span class="sub" title={subtitle}>{subtitle}</span>
      {/if}
    </div>
    <button
      class="btn ghost up"
      onclick={onUp}
      disabled={path === "/"}
      title="На уровень выше"
      aria-label="На уровень выше"
    >
      ↑
    </button>
  </header>

  <div class="pathbar" title={path}>
    <span class="path">{path}</span>
  </div>

  <div class="list" class:loading>
    {#if loading}
      <div class="empty">Загрузка…</div>
    {:else if entries.length === 0}
      <div class="empty">{emptyText}</div>
    {:else}
      {#each entries as entry (entry.path)}
        <button
          type="button"
          class="row"
          class:selected={selected?.path === entry.path}
          class:hidden={entry.hidden}
          onclick={() => onSelect(entry)}
          ondblclick={() => onOpen(entry)}
          title={entry.name}
        >
          <span class="cell icon">{icon(entry.kind)}</span>
          <span class="cell name">{entry.name}{entry.kind === "symlink" ? " ↗" : ""}</span>
          <span class="cell size">{formatSize(entry.size, entry.kind)}</span>
          <span class="cell mtime">{formatDate(entry.modified)}</span>
        </button>
      {/each}
    {/if}
  </div>

  <footer class="panel-foot">
    <span class="muted">
      {#if total > entries.length}
        {entries.length} из {total}
      {:else}
        {total} объектов
      {/if}
    </span>
  </footer>
</section>

<style>
  .panel {
    display: flex;
    flex-direction: column;
    min-height: 0;
    background: var(--bg-elev);
    border: 1px solid var(--border);
    border-radius: 10px;
    overflow: hidden;
  }

  .panel-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 8px;
    padding: 8px 10px;
    border-bottom: 1px solid var(--border);
  }

  .titles {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  h2 {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
    letter-spacing: 0.02em;
  }

  .sub {
    color: var(--muted);
    font-size: 11px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 46ch;
  }

  .up {
    width: 30px;
    height: 28px;
    padding: 0;
    line-height: 1;
  }

  .pathbar {
    padding: 6px 10px;
    background: #161a20;
    border-bottom: 1px solid var(--border);
    font-family: ui-monospace, "Cascadia Mono", Consolas, monospace;
    font-size: 12px;
    color: var(--accent);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .list {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    overflow-x: hidden;
  }

  .list.loading {
    opacity: 0.6;
  }

  .row {
    display: grid;
    grid-template-columns: 26px minmax(0, 1fr) 92px 108px;
    align-items: center;
    width: 100%;
    padding: 4px 10px;
    border: 0;
    border-bottom: 1px solid rgba(43, 50, 60, 0.45);
    background: transparent;
    text-align: left;
    cursor: default;
  }

  .row:hover {
    background: #222833;
  }

  .row.selected {
    background: var(--accent-soft);
    box-shadow: inset 2px 0 0 var(--accent);
  }

  .row.hidden .name {
    opacity: 0.55;
  }

  .cell {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .icon {
    font-size: 14px;
  }

  .size,
  .mtime {
    text-align: right;
    color: var(--muted);
    font-family: ui-monospace, "Cascadia Mono", Consolas, monospace;
    font-size: 11px;
  }

  .empty {
    padding: 24px 12px;
    text-align: center;
    color: var(--muted);
  }

  .panel-foot {
    padding: 4px 10px;
    border-top: 1px solid var(--border);
    background: #161a20;
    font-size: 11px;
  }
</style>
