import { GrantState as State } from "../api";

/** Shows whether a grant still covers the saved workflow's access. */
export function GrantState({ state }: { state: State }) {
  return state === "valid" ? (
    <span className="grant-state ok">Active</span>
  ) : (
    <span
      className="grant-state stale"
      title="The workflow's access changed after this grant. Grant it again to use it."
    >
      Needs review
    </span>
  );
}
