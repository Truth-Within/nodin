import { invoke } from "@tauri-apps/api/core";
const pause = () => new Promise((r) => setTimeout(r, 100));
async function until(test: () => boolean) {
  for (let i = 0; i < 100; i++) {
    if (test()) return;
    await pause();
  }
  throw new Error("UI condition timed out");
}
export async function runSmoke() {
  try {
    await until(() => document.querySelectorAll("select option").length > 1);
    const select = document.querySelector("select")!;
    const setter = Object.getOwnPropertyDescriptor(
      HTMLSelectElement.prototype,
      "value",
    )!.set!;
    setter.call(select, "rust-hello");
    select.dispatchEvent(new Event("change", { bubbles: true }));
    await until(
      () => document.querySelectorAll(".react-flow__node").length === 2,
    );
    const run = Array.from(document.querySelectorAll("button")).find(
      (b) => b.textContent === "Run workflow",
    )!;
    run.click();
    await until(
      () =>
        document.querySelector('[role="status"]')?.textContent ===
        "Execution succeeded",
    );
    await invoke("engine_call", {
      method: "save",
      payload: {
        schemaVersion: 1,
        id: "smoke-approval",
        name: "Approval test",
        nodes: [
          { id: "approve", type: "flow.approval" },
          { id: "end", type: "data.set", parameters: { value: "approved" } },
        ],
        connections: [{ from: "approve", to: "end", port: "out" }],
      },
    });
    await invoke("engine_call", {
      method: "run",
      payload: { id: "smoke-approval", input: null },
    });
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Refresh")!
      .click();
    await until(() =>
      Array.from(document.querySelectorAll("button")).some((b) =>
        b.textContent?.startsWith("Approve and resume smoke-approval"),
      ),
    );
    Array.from(document.querySelectorAll("button"))
      .find((b) =>
        b.textContent?.startsWith("Approve and resume smoke-approval"),
      )!
      .click();
    await until(
      () =>
        !Array.from(document.querySelectorAll("button")).some((b) =>
          b.textContent?.startsWith("Approve and resume smoke-approval"),
        ),
    );
    const history = await invoke<unknown[]>("engine_call", {
      method: "runs",
      payload: {},
    });
    const hello = history.find(
      (r: any) => r.workflow_id === "rust-hello",
    ) as any;
    if (hello?.workflow?.settings?.timeout !== 30)
      throw new Error("Editor did not preserve workflow timeout");
    await invoke("smoke_finish", {
      report: {
        passed: true,
        nodes: document.querySelectorAll(".react-flow__node").length,
        history,
        checks: [
          "native window rendered React Flow",
          "CLI workflow loaded through Tauri IPC",
          "UI run clicked",
          "Rust execution succeeded",
          "shared SQLite history inspected",
          "approval button resumes persisted checkpoint",
        ],
      },
    });
  } catch (e) {
    await invoke("smoke_finish", {
      report: { passed: false, error: String(e) },
    });
  }
}
