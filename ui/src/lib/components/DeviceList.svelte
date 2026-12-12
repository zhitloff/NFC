<script lang="ts">
  import type { DiscoveredDevice } from "../types";

  interface Props {
    devices: DiscoveredDevice[];
    selectedFingerprint: string | null;
    onSelect: (fingerprint: string) => void;
    onRefresh: () => void;
  }

  let { devices, selectedFingerprint, onSelect, onRefresh }: Props = $props();
</script>

<div class="strip">
  <span class="label">Устройства:</span>

  {#if devices.length === 0}
    <span class="muted">поиск в локальной сети…</span>
  {/if}

  {#each devices as device (device.info.fingerprint)}
    <button
      type="button"
      class="chip"
      class:active={selectedFingerprint === device.info.fingerprint}
      onclick={() => onSelect(device.info.fingerprint)}
      title={`${device.info.alias} · ${device.addresses[0] ?? "?"}:${device.info.port} · ${device.info.deviceModel ?? "?"}`}
    >
      <span class="dot online"></span>
      <span class="alias">{device.info.alias}</span>
      <span class="addr">{device.addresses[0] ?? ""}</span>
    </button>
  {/each}

  <button class="btn ghost refresh" onclick={onRefresh} title="Обновить список">⟳</button>
</div>

<style>
  .strip {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--border);
    background: var(--bg-elev);
    overflow-x: auto;
  }

  .label {
    color: var(--muted);
    font-size: 12px;
    flex: none;
  }

  .chip {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 4px 10px;
    border: 1px solid var(--border);
    border-radius: 999px;
    background: #1f242c;
    cursor: pointer;
    white-space: nowrap;
  }

  .chip:hover {
    border-color: var(--accent);
  }

  .chip.active {
    border-color: var(--accent);
    background: var(--accent-soft);
  }

  .alias {
    font-weight: 600;
  }

  .addr {
    color: var(--muted);
    font-family: ui-monospace, "Cascadia Mono", Consolas, monospace;
    font-size: 11px;
  }

  .refresh {
    margin-left: auto;
    flex: none;
  }
</style>
