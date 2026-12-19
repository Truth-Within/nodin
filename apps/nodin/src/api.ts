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
/** `invalid`: the workflow's access changed after the grant; it needs review. */
export type GrantState = "valid" | "invalid";
export type FileGrant = {
  id: string;
  workflow: string;
  alias: string;
  root: string;
  writable: boolean;
  state: GrantState;
};
export type HttpGrant = {
  id: string;
  workflow: string;
  origin: string;
  methods: string[];
  state: GrantState;
};
export type CredentialGrant = {
  id: string;
  workflow: string;
  credential: string;
  state: GrantState;
};
export type PluginSummary = { id: string; name: string; version: string };

export const rpc = <T>(method: string, payload: unknown = {}): Promise<T> =>
  invoke("engine_call", { method, payload });

/**
 * Security-sensitive actions. Each opens a native confirmation owned by Rust
 * (folder paths come from the native picker); the result is `{cancelled: true}`
 * when the user declines.
 */
export type Confirmed<T> = T | { cancelled: true };
export const isCancelled = (r: unknown): r is { cancelled: true } =>
  typeof r === "object" &&
  r !== null &&
  (r as { cancelled?: boolean }).cancelled === true;
export const confirmed = {
  grantFolder: (workflow: string, alias: string, write: boolean) =>
    invoke<Confirmed<FileGrant>>("grant_folder", { workflow, alias, write }),
  grantHttp: (workflow: string, origin: string, methods: string[]) =>
    invoke<Confirmed<HttpGrant>>("grant_http", { workflow, origin, methods }),
  grantCredential: (workflow: string, credential: string) =>
    invoke<Confirmed<CredentialGrant>>("grant_credential", {
      workflow,
      credential,
    }),
  deleteWorkflow: <T>(workflow: string) =>
    invoke<Confirmed<T>>("delete_workflow", { workflow }),
  deleteCredential: (id: string) =>
    invoke<Confirmed<unknown>>("delete_credential", { id }),
};
/** Tell the native close guard whether the editor holds unsaved changes. */
export const reportUnsaved = (dirty: boolean, name: string) =>
  invoke("set_unsaved", { dirty, name }).catch(() => {});
