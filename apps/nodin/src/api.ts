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
  waitingScope?: string;
  /** Present while the run is waiting_timer or waiting_event (ADR-010). */
  wait?: {
    id: string;
    mode: "time" | "event";
    node: string;
    path?: string;
    scope?: string;
    dueAt?: number;
    event?: string;
  };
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
export type PluginTrust = "local-unsigned" | "signed" | "revoked" | "untrusted";
export type PluginSummary = {
  id: string;
  name: string;
  version: string;
  trust?: PluginTrust;
};
export const trustLabel = (trust?: PluginTrust) =>
  trust === "signed"
    ? "Signed by a trusted publisher"
    : trust === "revoked"
      ? "Revoked: cannot run"
      : trust === "untrusted"
        ? "Publisher no longer trusted: cannot run"
        : "Local unsigned, data only";

type Args = Record<string, unknown>;
/**
 * Scoped IPC (ADR-006): each engine operation is its own Rust command with
 * typed arguments. There is no generic bridge; granting access and deleting
 * data use the native-confirmation commands in `confirmed`.
 */
const commands: Record<string, [string, (p: Args) => Args]> = {
  list: ["workflows_list", () => ({})],
  get: ["workflow_get", (p) => ({ id: p.id })],
  save: ["workflow_save", (p) => ({ workflow: p })],
  validate: ["workflow_validate", (p) => ({ workflow: p })],
  run: ["workflow_run", (p) => ({ id: p.id, input: p.input ?? null })],
  runs: ["runs_list", () => ({})],
  run_get: ["run_get", (p) => ({ id: p.id })],
  cancel: ["run_cancel", (p) => ({ id: p.id })],
  resume: [
    "run_resume",
    (p) => ({
      id: p.id,
      acknowledgeSideEffects: p.acknowledgeSideEffects === true,
    }),
  ],
  approve: ["run_approve", (p) => ({ id: p.id })],
  resume_wait: [
    "run_resume_wait",
    (p) => ({
      id: p.id,
      waitId: p.waitId,
      payload: p.payload === undefined ? null : p.payload,
      early: p.early === true,
    }),
  ],
  /** Pure preview: evaluated in Rust with the engine's limits, no I/O. */
  expr_eval: [
    "expr_eval",
    (p) => ({
      expression: p.expression,
      env: p.env ?? null,
      language: p.language ?? 2,
      strict: p.strict === true,
    }),
  ],
  grants: ["grants_list", (p) => ({ workflow: p.workflow ?? null })],
  file_grants: ["file_grants", () => ({})],
  http_grants: ["http_grants", () => ({})],
  revoke_grant: ["grant_revoke", (p) => ({ id: p.id })],
  audit: [
    "audit_events",
    (p) => ({ workflow: p.workflow ?? null, limit: p.limit ?? null }),
  ],
  credentials: ["credentials_list", () => ({})],
  credential_grants: ["credential_grants", () => ({})],
  credential_set: [
    "credential_set",
    (p) => ({ id: p.id, secret: p.secret, replace: p.replace === true }),
  ],
  credential_revoke: [
    "credential_revoke",
    (p) => ({ workflow: p.workflow, credential: p.credential }),
  ],
  integrations: ["node_types", () => ({})],
  node_catalog: ["node_catalog", () => ({})],
  plugins: ["plugins_list", () => ({})],
};
export const rpc = <T>(method: string, payload: unknown = {}): Promise<T> => {
  const entry = commands[method];
  if (!entry) return Promise.reject(new Error("Unknown engine operation"));
  return invoke<T>(entry[0], entry[1]((payload ?? {}) as Args));
};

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
  removePlugin: (id: string) =>
    invoke<Confirmed<unknown>>("plugin_remove", { id }),
  /** Signed packages install directly; unsigned manifests ask natively first. */
  installPlugin: (manifest: unknown, replace: boolean) =>
    invoke<Confirmed<unknown>>("plugin_install", { manifest, replace }),
};
/** Tell the native close guard whether the editor holds unsaved changes. */
export const reportUnsaved = (dirty: boolean, name: string) =>
  invoke("set_unsaved", { dirty, name }).catch(() => {});
