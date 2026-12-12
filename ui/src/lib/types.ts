export type DeviceType = "mobile" | "desktop" | "web" | "headless" | "server";

export interface Capabilities {
  browse: boolean;
  download: boolean;
  upload: boolean;
}

export interface DeviceInfo {
  alias: string;
  version: string;
  deviceModel: string | null;
  deviceType: DeviceType;
  fingerprint: string;
  port: number;
  protocol: string;
  capabilities: Capabilities;
}

export interface DiscoveredDevice {
  info: DeviceInfo;
  addresses: string[];
  lastSeen: number;
}

export type EntryKind = "file" | "directory" | "symlink";

export interface FileEntry {
  name: string;
  path: string;
  kind: EntryKind;
  size: number;
  modified: number | null;
  hidden: boolean;
  readonly: boolean;
}

export interface BrowseResponse {
  path: string;
  parent: string | null;
  entries: FileEntry[];
  total: number;
  offset: number;
  limit: number;
}

export interface ServerStatus {
  running: boolean;
  port: number;
  root: string;
  writable: boolean;
  alias: string;
  fingerprint: string;
  version: string;
}

export interface Config {
  alias: string;
  sharedRoot: string;
  port: number;
  allowWrites: boolean;
}

export type Direction = "download" | "upload";

export type CoreEvent =
  | { type: "deviceFound"; device: DiscoveredDevice }
  | { type: "deviceLost"; fingerprint: string }
  | { type: "serverStarted"; port: number }
  | { type: "serverStopped" }
  | {
      type: "transferProgress";
      id: string;
      direction: Direction;
      path: string;
      done: number;
      total: number;
    }
  | { type: "transferDone"; id: string; direction: Direction; path: string }
  | {
      type: "transferFailed";
      id: string;
      direction: Direction;
      path: string;
      error: string;
    };

export interface Transfer {
  id: string;
  direction: Direction;
  path: string;
  done: number;
  total: number;
  status: "active" | "done" | "failed";
  error?: string;
}
