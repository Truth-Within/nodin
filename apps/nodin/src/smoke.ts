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
  let pendingCredential: string | null = null;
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
    document.querySelector("details")!.open = true;
    const manifest = document.querySelector<HTMLTextAreaElement>(
      '[aria-label="Plugin manifest JSON"]',
    )!;
    Object.getOwnPropertyDescriptor(
      HTMLTextAreaElement.prototype,
      "value",
    )!.set!.call(
      manifest,
      JSON.stringify({
        schemaVersion: 1,
        id: "smoke-plugin",
        name: "Smoke plugin",
        version: "1.0.0",
        base: "data.set",
        parameters: { value: 42 },
      }),
    );
    manifest.dispatchEvent(new Event("input", { bubbles: true }));
    await pause();
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Install integration")!
      .click();
    await until(() =>
      Array.from(document.querySelectorAll("button.library")).some(
        (b) => b.textContent === "plugin.smoke-plugin",
      ),
    );
    await invoke("engine_call", {
      method: "save",
      payload: {
        schemaVersion: 1,
        id: "plugin-smoke",
        name: "Plugin smoke",
        nodes: [{ id: "n", type: "plugin.smoke-plugin" }],
      },
    });
    const pluginRun = await invoke<any>("engine_call", {
      method: "run",
      payload: { id: "plugin-smoke", input: null },
    });
    if (pluginRun.nodes.n.output !== 42)
      throw new Error("Installed plugin did not execute");
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Remove smoke-plugin")!
      .click();
    await until(
      () =>
        !Array.from(document.querySelectorAll("button.library")).some(
          (b) => b.textContent === "plugin.smoke-plugin",
        ),
    );
    const waiting = await invoke<any>("engine_call", {
      method: "run",
      payload: { id: "smoke-approval", input: null },
    });
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Refresh")!
      .click();
    await until(() =>
      Array.from(document.querySelectorAll("button")).some((b) =>
        b.textContent?.startsWith("Cancel smoke-approval"),
      ),
    );
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent?.startsWith("Cancel smoke-approval"))!
      .click();
    await until(
      () =>
        !Array.from(document.querySelectorAll("button")).some((b) =>
          b.textContent?.startsWith("Cancel smoke-approval"),
        ),
    );
    const cancelledHistory = await invoke<any[]>("engine_call", {
      method: "runs",
      payload: {},
    });
    if (
      cancelledHistory.find((r) => r.id === waiting.id)?.status !== "cancelled"
    )
      throw new Error("UI cancellation did not persist");
    const grants = await invoke<any[]>("engine_call", {
      method: "file_grants",
      payload: {},
    });
    const root = grants.find((g) => g.workflow === "rust-hello")?.root;
    if (!root)
      throw new Error(
        "Filesystem smoke fixture requires a rust-hello folder grant",
      );
    await invoke("engine_call", {
      method: "save",
      payload: {
        schemaVersion: 1,
        id: "smoke-files",
        name: "Filesystem smoke",
        nodes: [
          {
            id: "create",
            type: "file.create",
            parameters: {
              path: "desktop-created.txt",
              text: "Created through nodin desktop",
            },
          },
        ],
      },
    });
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Refresh")!
      .click();
    await until(() =>
      Array.from(select.options).some((o) => o.value === "smoke-files"),
    );
    setter.call(select, "smoke-files");
    select.dispatchEvent(new Event("change", { bubbles: true }));
    await until(
      () => document.querySelectorAll(".react-flow__node").length === 1,
    );
    const folder = document.querySelector<HTMLInputElement>(
      '[aria-label="Granted folder path"]',
    )!;
    (folder.closest("details") as HTMLDetailsElement).open = true;
    Object.getOwnPropertyDescriptor(
      HTMLInputElement.prototype,
      "value",
    )!.set!.call(folder, root);
    folder.dispatchEvent(new Event("input", { bubbles: true }));
    folder
      .closest("details")!
      .querySelector<HTMLInputElement>('input[type="checkbox"]')!
      .click();
    await pause();
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Save and grant folder access")!
      .click();
    await until(
      () =>
        document.querySelector('[role="status"]')?.textContent ===
        "Folder access granted to this workflow definition",
    );
    run.click();
    await until(
      () =>
        document.querySelector('[role="status"]')?.textContent ===
        "Execution succeeded",
    );
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Revoke folder access")!
      .click();
    await until(
      () =>
        document.querySelector('[role="status"]')?.textContent ===
        "Folder grant revoked",
    );
    const httpGrants = await invoke<any[]>("engine_call", {
      method: "http_grants",
      payload: {},
    });
    const origin = httpGrants.find((g) => g.workflow === "rust-hello")?.origin;
    if (!origin)
      throw new Error("HTTP smoke requires a rust-hello origin grant");
    await invoke("engine_call", {
      method: "save",
      payload: {
        schemaVersion: 1,
        id: "smoke-http",
        name: "HTTP smoke",
        nodes: [
          {
            id: "request",
            type: "http.request",
            parameters: { url: origin + "/", method: "GET" },
          },
        ],
      },
    });
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Refresh")!
      .click();
    await until(() =>
      Array.from(select.options).some((o) => o.value === "smoke-http"),
    );
    setter.call(select, "smoke-http");
    select.dispatchEvent(new Event("change", { bubbles: true }));
    await pause();
    const httpOrigin = document.querySelector<HTMLInputElement>(
      '[aria-label="Allowed HTTP origin"]',
    )!;
    (httpOrigin.closest("details") as HTMLDetailsElement).open = true;
    Object.getOwnPropertyDescriptor(
      HTMLInputElement.prototype,
      "value",
    )!.set!.call(httpOrigin, origin);
    httpOrigin.dispatchEvent(new Event("input", { bubbles: true }));
    await pause();
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Save and grant HTTP access")!
      .click();
    await until(
      () =>
        document.querySelector('[role="status"]')?.textContent ===
        "HTTP access granted to this workflow definition",
    );
    run.click();
    await until(
      () =>
        document.querySelector('[role="status"]')?.textContent ===
        "Execution succeeded",
    );
    const httpHistory = await invoke<any[]>("engine_call", {
      method: "runs",
      payload: {},
    });
    const httpRun = httpHistory.find((r) => r.workflow_id === "smoke-http");
    if (httpRun?.nodes?.request?.output?.json?.nodin !== "http-smoke")
      throw new Error("Desktop HTTP response mismatch");
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Revoke HTTP access")!
      .click();
    await until(
      () =>
        document.querySelector('[role="status"]')?.textContent ===
        "HTTP grant revoked",
    );
    const credentialId = "smoke-" + crypto.randomUUID();
    const credentialInput = document.querySelector<HTMLInputElement>(
      '[aria-label="Credential identifier"]',
    )!;
    (credentialInput.closest("details") as HTMLDetailsElement).open = true;
    const inputSetter = Object.getOwnPropertyDescriptor(
      HTMLInputElement.prototype,
      "value",
    )!.set!;
    inputSetter.call(credentialInput, credentialId);
    credentialInput.dispatchEvent(new Event("input", { bubbles: true }));
    const tokenInput = document.querySelector<HTMLInputElement>(
      '[aria-label="Bearer token"]',
    )!;
    inputSetter.call(tokenInput, "disposable-" + crypto.randomUUID());
    tokenInput.dispatchEvent(new Event("input", { bubbles: true }));
    await pause();
    pendingCredential = credentialId;
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Store credential")!
      .click();
    await until(
      () =>
        document.querySelector('[role="status"]')?.textContent ===
        "Credential stored securely",
    );
    if (tokenInput.value !== "")
      throw new Error("Credential field was not cleared");
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === `Grant ${credentialId} to workflow`)!
      .click();
    await until(
      () =>
        document.querySelector('[role="status"]')?.textContent ===
        "Credential granted to this workflow definition",
    );
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === `Revoke credential ${credentialId}`)!
      .click();
    await until(
      () =>
        document.querySelector('[role="status"]')?.textContent ===
        "Credential access revoked",
    );
    await invoke("engine_call", {
      method: "credential_delete",
      payload: { id: credentialId },
    });
    pendingCredential = null;
    await invoke("engine_call", {
      method: "save",
      payload: {
        schemaVersion: 1,
        id: "smoke-recovery",
        name: "Recovery smoke",
        nodes: [
          {
            id: "read",
            type: "file.read",
            parameters: { path: "desktop-created.txt" },
          },
        ],
      },
    });
    const failedRun = await invoke<any>("engine_call", {
      method: "run",
      payload: { id: "smoke-recovery", input: null },
    });
    if (failedRun.status !== "failed")
      throw new Error("Recovery fixture should fail without a grant");
    await invoke("engine_call", {
      method: "grant_files",
      payload: { id: "smoke-recovery", root, write: false },
    });
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Refresh")!
      .click();
    await until(() =>
      Array.from(document.querySelectorAll("button")).some((b) =>
        b.textContent?.startsWith("Resume smoke-recovery"),
      ),
    );
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent?.startsWith("Resume smoke-recovery"))!
      .click();
    await until(
      () =>
        !!document.querySelector('[aria-label="Review execution recovery"]'),
    );
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Resume reviewed execution")!
      .click();
    await until(
      () =>
        document.querySelector('[role="status"]')?.textContent ===
        "Resumed execution succeeded",
    );
    const recoveredHistory = await invoke<any[]>("engine_call", {
      method: "runs",
      payload: {},
    });
    const recovered = recoveredHistory.find((r) => r.id === failedRun.id);
    if (recovered?.recoveries?.length !== 1 || recovered.status !== "succeeded")
      throw new Error("Recovery history not persisted");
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
          "desktop installs declarative plugin and refreshes node library",
          "installed plugin executes through shared Rust engine",
          "desktop removes plugin and refreshes node library",
          "desktop cancels waiting execution and persists cancelled status",
          "desktop grants a folder, creates a file, and revokes access",
          "desktop grants HTTP access, requests a real server, inspects JSON and revokes access",
          "desktop stores disposable native credential, clears input, grants and revokes access; cleanup deletes entry",
          "desktop presents recovery review and resumes failed run with persisted recovery history",
        ],
      },
    });
  } catch (e) {
    if (pendingCredential) {
      try {
        await invoke("engine_call", {
          method: "credential_delete",
          payload: { id: pendingCredential },
        });
      } catch {
        /* report original failure */
      }
    }
    await invoke("smoke_finish", {
      report: { passed: false, error: String(e) },
    });
  }
}
