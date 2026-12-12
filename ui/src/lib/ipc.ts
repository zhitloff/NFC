import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  BrowseResponse,
  Config,
  CoreEvent,
  DeviceInfo,
  DiscoveredDevice,
  ServerStatus,
} from "./types";

export const api = {
  identity: () => invoke<DeviceInfo>("get_identity"),
  config: () => invoke<Config>("get_config"),
  status: () => invoke<ServerStatus>("server_status"),
  devices: () => invoke<DiscoveredDevice[]>("list_devices"),

  startServer: () => invoke<ServerStatus>("start_server"),
  stopServer: () => invoke<ServerStatus>("stop_server"),
  setAlias: (alias: string) => invoke<DeviceInfo>("set_alias", { alias }),

  browseLocal: (path: string, offset = 0, limit = 500) =>
    invoke<BrowseResponse>("browse_local", { path, offset, limit }),

  browsePeer: (fingerprint: string, path: string, offset = 0, limit = 500) =>
    invoke<BrowseResponse>("browse_peer", { fingerprint, path, offset, limit }),

  download: (fingerprint: string, remotePath: string, destDir: string) =>
    invoke<string>("download_file", { fingerprint, remotePath, destDir }),

  upload: (fingerprint: string, localPath: string, remoteDir: string) =>
    invoke<string>("upload_file", { fingerprint, localPath, remoteDir }),

  onEvent: (handler: (event: CoreEvent) => void): Promise<UnlistenFn> =>
    listen<CoreEvent>("nfc://event", (event) => handler(event.payload)),
};

export function parentOf(path: string): string {
  if (path === "/" || path === "") return "/";
  const index = path.lastIndexOf("/");
  return index <= 0 ? "/" : path.slice(0, index);
}

export function formatSize(bytes: number, kind: string): string {
  if (kind === "directory") return "<DIR>";
  if (bytes < 1024) return `${bytes} Б`;
  const units = ["КБ", "МБ", "ГБ", "ТБ"];
  let value = bytes / 1024;
  let unit = 0;
  while (value >= 1024 && unit < units.length - 1) {
    value /= 1024;
    unit += 1;
  }
  return `${value < 10 ? value.toFixed(1) : Math.round(value)} ${units[unit]}`;
}

export function formatDate(ms: number | null): string {
  if (!ms) return "";
  const date = new Date(ms);
  if (Number.isNaN(date.getTime())) return "";
  return date.toLocaleString("ru-RU", {
    day: "2-digit",
    month: "2-digit",
    year: "2-digit",
    hour: "2-digit",
    minute: "2-digit",
  });
}
