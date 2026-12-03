export type OsKind = "macos" | "windows" | "linux" | "unknown";
export type ServiceStatus = "stopped" | "starting" | "running" | "error";
export type PeerStatus = "discovered" | "pairing" | "connected" | "offline" | "rejected";

export interface ScreenInfo {
  id: string;
  nativeId: string;
  ownerDeviceId: string;
  ownerName: string;
  name: string;
  width: number;
  height: number;
  scaleFactor: number;
  x: number;
  y: number;
  primary: boolean;
  enabled: boolean;
  online: boolean;
}

export interface DeviceInfo {
  id: string;
  name: string;
  os: OsKind;
  version: string;
}

export interface PeerInfo extends DeviceInfo {
  status: PeerStatus;
  address?: string;
  latencyMs?: number;
  fingerprint?: string;
  pairingCode?: string;
  lastSeenAt: number;
  screens: ScreenInfo[];
}

export interface PermissionState {
  accessibility: boolean;
  inputMonitoring: boolean;
  requiresAction: boolean;
  helpText: string;
}

export interface ElevationState {
  required: boolean;
  elevated: boolean;
  helpText: string;
}

export interface SharingSettings {
  takeControlOnLocalInput: boolean;
  launchAtLogin: boolean;
  syncClipboard: boolean;
  keyInputMode: "text" | "raw";
}

export interface ActivityLog {
  id: string;
  timestamp: number;
  level: "info" | "warning" | "error";
  message: string;
}

export interface AppSnapshot {
  localDevice: DeviceInfo;
  serviceStatus: ServiceStatus;
  sharingEnabled: boolean;
  activeControllerId: string;
  activeScreenId?: string;
  listenPort?: number;
  permission: PermissionState;
  elevation: ElevationState;
  screens: ScreenInfo[];
  peers: PeerInfo[];
  settings: SharingSettings;
  logs: ActivityLog[];
}
