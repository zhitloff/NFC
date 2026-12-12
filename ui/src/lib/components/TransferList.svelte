<script lang="ts">
  import { formatSize } from "../ipc";
  import type { Transfer } from "../types";

  interface Props {
    transfers: Transfer[];
  }

  let { transfers }: Props = $props();

  function percent(transfer: Transfer): number {
    if (transfer.total <= 0) return 0;
    return Math.min(100, Math.round((transfer.done / transfer.total) * 100));
  }

  function fileName(path: string): string {
    const parts = path.split("/");
    return parts[parts.length - 1] || path;
  }
</script>

{#if transfers.length > 0}
  <footer class="transfers">
    {#each transfers.slice(0, 4) as transfer (transfer.id)}
      <div class="transfer">
        <span class="dir" class:upload={transfer.direction === "upload"}>
          {transfer.direction === "download" ? "↓" : "↑"}
        </span>
        <span class="name" title={transfer.path}>{fileName(transfer.path)}</span>
        <div class="bar">
          <div
            class="fill"
            class:done={transfer.status === "done"}
            class:failed={transfer.status === "failed"}
            style={`width: ${transfer.status === "done" ? 100 : percent(transfer)}%`}
          ></div>
        </div>
        <span
          class="status"
          title={transfer.status === "failed" ? (transfer.error ?? "ошибка") : undefined}
        >
          {#if transfer.status === "failed"}
            ошибка · {transfer.error ?? "неизвестная"}
          {:else if transfer.status === "done"}
            готово
          {:else}
            {formatSize(transfer.done, "file")} / {formatSize(transfer.total, "file")}
          {/if}
        </span>
      </div>
    {/each}
  </footer>
{/if}

<style>
  .transfers {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 6px 12px;
    border-top: 1px solid var(--border);
    background: var(--bg-elev);
  }

  .transfer {
    display: grid;
    grid-template-columns: 18px minmax(0, 1fr) 220px 170px;
    align-items: center;
    gap: 10px;
    font-size: 12px;
  }

  .dir {
    color: var(--ok);
    font-weight: 700;
  }

  .dir.upload {
    color: var(--accent);
  }

  .name {
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }

  .bar {
    height: 6px;
    border-radius: 4px;
    background: #262d37;
    overflow: hidden;
  }

  .fill {
    height: 100%;
    background: var(--accent);
    transition: width 0.15s linear;
  }

  .fill.done {
    background: var(--ok);
  }

  .fill.failed {
    background: var(--danger);
  }

  .status {
    text-align: right;
    color: var(--muted);
    font-family: ui-monospace, "Cascadia Mono", Consolas, monospace;
    font-size: 11px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
