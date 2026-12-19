// Narrow typed wrapper over the single Tauri IPC command. The Rust engine
// remains authoritative for validation, permissions and execution rules.
import { invoke } from "@tauri-apps/api/core";

export type RunNode = {
  status: string;
  attempts?: number;
  output?: unknown;
  error?: string;
};
export type Run = {
  id: string;
  workflow_id: string;
  status: string;
  waitingNode?: string;
  created?: number;
  finished?: number;
  error?: string;
  nodes?: Record<string, RunNode>;
  workflow?: { name?: string; nodes?: { id: string; type: string }[] };
  approvals?: unknown[];
  recoveries?: unknown[];
};
export type WorkflowNode = {
  [key: string]: unknown;
  id: string;
  type: string;
  parameters: unknown;
  position?: { x: number; y: number };
};
export type Workflow = {
  [key: string]: unknown;
  schemaVersion: number;
  id: string;
  name: string;
  nodes: WorkflowNode[];
  connections: { from: string; to: string; port: string }[];
};
export type WorkflowSummary = { id: string; name: string };
export type FileGrant = { workflow: string; root: string; writable: boolean };
export type HttpGrant = { workflow: string; origin: string; methods: string[] };
export type CredentialGrant = { workflow: string; credential: string };
export type PluginSummary = { id: string; name: string; version: string };

export const rpc = <T>(method: string, payload: unknown = {}): Promise<T> =>
  invoke("engine_call", { method, payload });
