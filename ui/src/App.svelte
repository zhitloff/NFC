<script lang="ts">
  import { onMount } from "svelte";
  import DeviceList from "./lib/components/DeviceList.svelte";
  import FilePanel from "./lib/components/FilePanel.svelte";
  import TransferList from "./lib/components/TransferList.svelte";
  import { api } from "./lib/ipc";
  import type {
    CoreEvent,
    DeviceInfo,
    DiscoveredDevice,
    FileEntry,
    ServerStatus,
    Transfer,
  } from "./lib/types";

  let identity = $state<DeviceInfo | null>(null);
  let status = $state<ServerStatus | null>(null);
  let devices = $state<DiscoveredDevice[]>([]);
  let transfers = $state<Transfer[]>([]);
  let toastMessage = $state<{ kind: "info" | "error"; text: string } | null>(null);
  let toastTimer: ReturnType<typeof setTimeout> | undefined;

  let selectedFingerprint = $state<string | null>(null);

  let localPath = $state("/");
  let localParent = $state<string | null>(null);
  let localEntries = $state<FileEntry[]>([]);
  let localTotal = $state(0);
  let localLoading = $state(false);
  let localSelection = $state<FileEntry | null>(null);

  let remotePath = $state("/");
  let remoteParent = $state<string | null>(null);
  let remoteEntries = $state<FileEntry[]>([]);
  let remoteTotal = $state(0);
  let remoteLoading = $state(false);
  let remoteSelection = $state<FileEntry | null>(null);

  const selectedDevice = $derived(
    devices.find((device) => device.info.fingerprint === selectedFingerprint) ?? null,
  );

  function toast(kind: "info" | "error", text: string) {
    toastMessage = { kind, text };
    clearTimeout(toastTimer);
    toastTimer = setTimeout(() => (toastMessage = null), 6000);
  }

  async function refreshStatus() {
    try {
      status = await api.status();
    } catch (err) {
      console.error(err);
    }
  }

  async function refreshDevices() {
    try {
      devices = await api.devices();
    } catch (err) {
      console.error(err);
    }
  }

  async function loadLocal(path: string, keepSelection = false) {
    localLoading = true;
    const previous = localSelection;
    try {
      const response = await api.browseLocal(path);
      localPath = response.path;
      localParent = response.parent;
      localEntries = response.entries;
      localTotal = response.total;
      localSelection =
        keepSelection && previous
          ? (response.entries.find((entry) => entry.path === previous.path) ?? null)
          : null;
    } catch (err) {
      toast("error", `Не удалось прочитать каталог: ${err}`);
    } finally {
      localLoading = false;
    }
  }

  /** A peer may have written into the shared folder while we were away. */
  function refreshOnFocus() {
    void refreshDevices();
    void loadLocal(localPath, true);
  }

  async function loadRemote(path: string) {
    if (!selectedFingerprint) return;
    remoteLoading = true;
    try {
      const response = await api.browsePeer(selectedFingerprint, path);
      remotePath = response.path;
      remoteParent = response.parent;
      remoteEntries = response.entries;
      remoteTotal = response.total;
      remoteSelection = null;
    } catch (err) {
      toast("error", `Устройство не ответило: ${err}`);
    } finally {
      remoteLoading = false;
    }
  }

  async function selectDevice(fingerprint: string) {
    selectedFingerprint = fingerprint;
    remotePath = "/";
    remoteParent = null;
    remoteEntries = [];
    remoteTotal = 0;
    remoteSelection = null;
    await loadRemote("/");
  }

  function openLocal(entry: FileEntry) {
    if (entry.kind === "directory") {
      void loadLocal(entry.path);
    } else {
      localSelection = entry;
    }
  }

  function openRemote(entry: FileEntry) {
    if (entry.kind === "directory") {
      void loadRemote(entry.path);
    } else {
      remoteSelection = entry;
    }
  }

  async function downloadSelected() {
    if (!selectedFingerprint || !remoteSelection) return;
    if (remoteSelection.kind === "directory") {
      toast("error", "Папки пока не скачиваются — выберите файл");
      return;
    }
    try {
      const destination = await api.download(
        selectedFingerprint,
        remoteSelection.path,
        localPath,
      );
      toast("info", `Скопировано: ${destination}`);
      await loadLocal(localPath);
    } catch (err) {
      toast("error", String(err));
    }
  }

  async function uploadSelected() {
    if (!selectedFingerprint) {
      toast("error", "Сначала выберите устройство");
      return;
    }
    if (!localSelection) {
      toast("error", "Выберите файл в локальной панели");
      return;
    }
    if (localSelection.kind === "directory") {
      toast("error", "Папки пока не отправляются — выберите файл");
      return;
    }
    try {
      const target = await api.upload(
        selectedFingerprint,
        localSelection.path,
        remotePath,
      );
      toast("info", `Отправлено: ${target}`);
      await loadRemote(remotePath);
    } catch (err) {
      toast("error", String(err));
    }
  }

  async function toggleServer() {
    try {
      status = status?.running ? await api.stopServer() : await api.startServer();
    } catch (err) {
      toast("error", String(err));
    }
  }

  function handleEvent(event: CoreEvent) {
    switch (event.type) {
      case "deviceFound": {
        const others = devices.filter(
          (device) => device.info.fingerprint !== event.device.info.fingerprint,
        );
        devices = [...others, event.device].sort((a, b) =>
          a.info.alias.localeCompare(b.info.alias),
        );
        break;
      }
      case "deviceLost":
        devices = devices.filter(
          (device) => device.info.fingerprint !== event.fingerprint,
        );
        if (selectedFingerprint === event.fingerprint) {
          selectedFingerprint = null;
          remoteEntries = [];
          remoteTotal = 0;
          remotePath = "/";
        }
        break;
      case "serverStarted":
      case "serverStopped":
        void refreshStatus();
        break;
      case "transferProgress": {
        const existing = transfers.find((transfer) => transfer.id === event.id);
        if (existing) {
          existing.done = event.done;
          existing.total = event.total;
          existing.status = "active";
        } else {
          const created: Transfer = {
            id: event.id,
            direction: event.direction,
            path: event.path,
            done: event.done,
            total: event.total,
            status: "active",
          };
          transfers = [created, ...transfers].slice(0, 20);
        }
        break;
      }
      case "transferDone": {
        const existing = transfers.find((transfer) => transfer.id === event.id);
        if (existing) {
          existing.status = "done";
          existing.done = existing.total;
        } else {
          // A tiny or empty file may finish before any progress event fires.
          const created: Transfer = {
            id: event.id,
            direction: event.direction,
            path: event.path,
            done: 0,
            total: 0,
            status: "done",
          };
          transfers = [created, ...transfers].slice(0, 20);
        }
        break;
      }
      case "transferFailed": {
        const existing = transfers.find((transfer) => transfer.id === event.id);
        if (existing) {
          existing.status = "failed";
          existing.error = event.error;
        } else {
          const created: Transfer = {
            id: event.id,
            direction: event.direction,
            path: event.path,
            done: 0,
            total: 0,
            status: "failed",
            error: event.error,
          };
          transfers = [created, ...transfers].slice(0, 20);
        }
        toast("error", `${event.path}: ${event.error}`);
        break;
      }
    }
  }

  onMount(() => {
    let disposed = false;
    const unlistenPromise = api.onEvent(handleEvent);

    void (async () => {
      try {
        const [me, current] = await Promise.all([api.identity(), api.status()]);
        if (disposed) return;
        identity = me;
        status = current;
        await refreshDevices();
        await loadLocal("/");
      } catch (err) {
        toast("error", `Ошибка инициализации: ${err}`);
      }
    })();

    return () => {
      disposed = true;
      void unlistenPromise.then((unlisten) => unlisten());
    };
  });
</script>

<svelte:window onfocus={refreshOnFocus} />

<div class="app">
  <header class="topbar">
    <div class="brand">
      <span class="logo">NFC</span>
      <div class="titles">
        <strong>Network File Commander<span class="version">v{status?.version ?? "…"}</span></strong>
        <span class="muted">
          {identity?.alias ?? "…"}
          {#if identity?.deviceModel}· {identity.deviceModel}{/if}
        </span>
      </div>
    </div>

    <div class="server">
      <span class="dot" class:online={Boolean(status?.running)}></span>
      <span class="muted">
        {status?.running ? `приём включён · порт ${status.port}` : "приём выключен"}
      </span>
      <button class="btn ghost" onclick={toggleServer}>
        {status?.running ? "Остановить" : "Запустить"}
      </button>
    </div>

    <div class="share" title={status?.root ?? ""}>
      <span class="muted">Открыто:</span>
      <span class="share-path">{status?.root ?? "…"}</span>
    </div>
  </header>

  <DeviceList
    {devices}
    {selectedFingerprint}
    onSelect={selectDevice}
    onRefresh={refreshDevices}
  />

  <main class="panels">
    <FilePanel
      title="Локально"
      subtitle={localPath}
      path={localPath}
      entries={localEntries}
      total={localTotal}
      selected={localSelection}
      loading={localLoading}
      onUp={() => localParent && loadLocal(localParent)}
      onOpen={openLocal}
      onSelect={(entry) => (localSelection = entry)}
    />

    <div class="actions">
      <button
        class="btn action"
        onclick={uploadSelected}
        disabled={!selectedFingerprint ||
          !localSelection ||
          localSelection.kind !== "file"}
        title="Отправить выбранный файл на устройство"
      >
        →
      </button>
      <span class="arrow-label muted">копировать</span>
      <button
        class="btn action"
        onclick={downloadSelected}
        disabled={!remoteSelection || remoteSelection.kind !== "file"}
        title="Скачать выбранный файл"
      >
        ←
      </button>
    </div>

    <FilePanel
      title={selectedDevice ? selectedDevice.info.alias : "Удалённое устройство"}
      subtitle={selectedDevice
        ? `${selectedDevice.addresses[0] ?? ""}:${selectedDevice.info.port}`
        : null}
      path={selectedDevice ? remotePath : "/"}
      entries={remoteEntries}
      total={remoteTotal}
      selected={remoteSelection}
      loading={remoteLoading}
      emptyText={selectedDevice
        ? "Папка пуста"
        : "Выберите устройство в списке выше"}
      onUp={() => remoteParent && loadRemote(remoteParent)}
      onOpen={openRemote}
      onSelect={(entry) => (remoteSelection = entry)}
    />
  </main>

  <TransferList {transfers} />

  {#if toastMessage}
    <div class="toast" class:error={toastMessage.kind === "error"}>
      {toastMessage.text}
    </div>
  {/if}
</div>

<style>
  .app {
    display: grid;
    grid-template-rows: auto auto minmax(0, 1fr) auto;
    height: 100%;
  }

  .topbar {
    display: flex;
    align-items: center;
    gap: 18px;
    padding: 10px 14px;
    border-bottom: 1px solid var(--border);
    background: #171b21;
  }

  .brand {
    display: flex;
    align-items: center;
    gap: 10px;
    min-width: 0;
  }

  .logo {
    display: grid;
    place-items: center;
    width: 34px;
    height: 34px;
    border-radius: 9px;
    background: linear-gradient(135deg, #4c8dff, #7a5cff);
    font-size: 11px;
    font-weight: 800;
    letter-spacing: 0.04em;
    color: #fff;
    flex: none;
  }

  .titles {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .titles strong {
    font-size: 13px;
    letter-spacing: 0.01em;
  }

  .version {
    margin-left: 8px;
    font-family: ui-monospace, "Cascadia Mono", Consolas, monospace;
    font-size: 10px;
    font-weight: 400;
    color: var(--muted);
    border: 1px solid var(--border);
    border-radius: 999px;
    padding: 1px 6px;
    vertical-align: 1px;
  }

  .titles .muted {
    font-size: 11px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 34ch;
  }

  .server {
    display: flex;
    align-items: center;
    gap: 8px;
    font-size: 12px;
  }

  .share {
    display: flex;
    align-items: baseline;
    gap: 6px;
    margin-left: auto;
    min-width: 0;
    font-size: 12px;
  }

  .share-path {
    font-family: ui-monospace, "Cascadia Mono", Consolas, monospace;
    font-size: 11px;
    color: var(--accent);
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
    max-width: 46ch;
    direction: rtl;
  }

  .panels {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 74px minmax(0, 1fr);
    gap: 10px;
    padding: 10px;
    min-height: 0;
  }

  .actions {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
  }

  .action {
    width: 44px;
    height: 36px;
    font-size: 16px;
    line-height: 1;
  }

  .arrow-label {
    font-size: 10px;
    text-transform: uppercase;
    letter-spacing: 0.08em;
  }

  .toast {
    position: fixed;
    right: 16px;
    bottom: 16px;
    max-width: min(560px, 70vw);
    padding: 10px 14px;
    border-radius: 8px;
    border: 1px solid var(--border);
    background: #20262f;
    box-shadow: 0 10px 30px rgba(0, 0, 0, 0.45);
    font-size: 12px;
    z-index: 10;
  }

  .toast.error {
    border-color: rgba(255, 107, 107, 0.5);
    color: #ffc9c9;
  }
</style>
