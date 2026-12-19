// Shared callbacks the panels use to talk to the editor shell.
export type EditorActions = {
  workflowId: string;
  busy: boolean;
  setBusy: (busy: boolean) => void;
  /** Persist the current editor definition through the engine. */
  save: () => Promise<void>;
  refresh: () => Promise<void>;
  notify: (message: string) => void;
  report: (error: unknown) => void;
};
