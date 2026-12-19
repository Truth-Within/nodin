import { invoke } from "@tauri-apps/api/core";
const pause = () => new Promise((r) => setTimeout(r, 100));
async function until(test: () => boolean) {
  for (let i = 0; i < 100; i++) {
    if (test()) return;
    await pause();
  }
  throw new Error("UI condition timed out");
}
const buttons = () => Array.from(document.querySelectorAll("button"));
const buttonNamed = (text: string) => {
  const found = buttons().find((b) => b.textContent === text);
  if (!found) throw new Error("Missing button: " + text);
  return found;
};
const statusText = () =>
  document.querySelector('[role="status"]')?.textContent ?? "";
function setField(
  element: HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement,
  value: string,
) {
  const prototype =
    element instanceof HTMLTextAreaElement
      ? HTMLTextAreaElement.prototype
      : element instanceof HTMLSelectElement
        ? HTMLSelectElement.prototype
        : HTMLInputElement.prototype;
  Object.getOwnPropertyDescriptor(prototype, "value")!.set!.call(
    element,
    value,
  );
  element.dispatchEvent(
    new Event(element instanceof HTMLSelectElement ? "change" : "input", {
      bubbles: true,
    }),
  );
}
const field = <T extends Element>(label: string) => {
  const found = document.querySelector<T>(`[aria-label="${label}"]`);
  if (!found) throw new Error("Missing field: " + label);
  return found;
};
/** Control associated with a visible <label> inside the right-hand panel. */
const labelled = <T extends HTMLElement>(text: string) => {
  const label = Array.from(
    document.querySelectorAll<HTMLLabelElement>(".inspector label"),
  ).find((l) => l.textContent?.trim() === text);
  const control = label?.htmlFor
    ? document.getElementById(label.htmlFor)
    : null;
  if (!control) throw new Error("Missing labelled control: " + text);
  return control as T;
};
const canvasNodes = () =>
  Array.from(document.querySelectorAll<HTMLElement>(".react-flow__node"));
const clickElement = (element: Element) =>
  element.dispatchEvent(
    new MouseEvent("click", { bubbles: true, cancelable: true }),
  );
/** Connect two nodes through React Flow's click-to-connect on real handles. */
async function connectHandles(
  sourceNode: HTMLElement,
  port: string,
  targetNode: HTMLElement,
) {
  const before = document.querySelectorAll(".react-flow__edge").length;
  const source = sourceNode.querySelector(
    `.react-flow__handle.source[data-port="${port}"]`,
  );
  const target = targetNode.querySelector(".react-flow__handle.target");
  if (!source || !target) throw new Error("Missing handle for port " + port);
  clickElement(source);
  await pause();
  clickElement(target);
  await until(
    () => document.querySelectorAll(".react-flow__edge").length === before + 1,
  );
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
    // Visual IF/ELSE built entirely through the editor UI.
    buttonNamed("New").click();
    await until(() => canvasNodes().length === 0);
    setField(field<HTMLInputElement>("Workflow name"), "UI branch smoke");
    for (const kind of ["logic.if", "data.set", "data.set"]) {
      Array.from(document.querySelectorAll<HTMLButtonElement>("button.library"))
        .find((b) => b.textContent === kind)!
        .click();
    }
    await until(() => canvasNodes().length === 3);
    const [ifNode, yesNode, noNode] = canvasNodes();
    const ports = Array.from(
      ifNode.querySelectorAll<HTMLElement>(".react-flow__handle.source"),
    ).map((h) => h.dataset.port);
    if (ports.join(",") !== "true,false,out")
      throw new Error("logic.if ports missing: " + ports.join(","));
    if (yesNode.querySelectorAll(".react-flow__handle.source").length !== 1)
      throw new Error("Plain nodes must expose one output");
    const configure = async (node: HTMLElement, parameters: unknown) => {
      clickElement(node);
      await until(
        () => !!document.querySelector('[aria-label="Node parameters JSON"]'),
      );
      setField(
        field<HTMLTextAreaElement>("Node parameters JSON"),
        JSON.stringify(parameters),
      );
      await pause();
      buttonNamed("Apply parameters").click();
      await until(() => statusText() === "Parameters applied; save to persist");
    };
    // Typed forms: logic.if and the true branch are configured through forms.
    clickElement(ifNode);
    await until(() => {
      try {
        return !!labelled("Left value");
      } catch {
        return false;
      }
    });
    setField(labelled<HTMLInputElement>("Left value"), "go");
    setField(labelled<HTMLInputElement>("Equals"), "go");
    clickElement(yesNode);
    await until(() => {
      try {
        return labelled<HTMLInputElement>("Value").value === "Hello from nodin";
      } catch {
        return false;
      }
    });
    setField(labelled<HTMLInputElement>("Value"), "took true branch");
    // Retry policy and workflow timeout controls.
    setField(labelled<HTMLInputElement>("Attempts"), "2");
    setField(labelled<HTMLInputElement>("Backoff seconds"), "0.1");
    setField(labelled<HTMLInputElement>("Workflow timeout seconds"), "45");
    // Advanced JSON: invalid input is explained and changes nothing.
    clickElement(noNode);
    await pause();
    setField(field<HTMLTextAreaElement>("Node parameters JSON"), "{not json");
    await pause();
    buttonNamed("Apply parameters").click();
    await until(() => statusText().startsWith("Parameters were not changed"));
    if (!document.querySelector('.inspector [role="alert"]'))
      throw new Error("Invalid JSON error was not shown inline");
    await configure(noNode, { value: "took false branch" });
    await connectHandles(ifNode, "true", yesNode);
    await connectHandles(ifNode, "false", noNode);
    const labels = Array.from(
      document.querySelectorAll(".react-flow__edge-text"),
    ).map((t) => t.textContent);
    if (!labels.includes("true") || !labels.includes("false"))
      throw new Error("Edge labels missing: " + labels.join(","));
    buttonNamed("Run workflow").click();
    await until(() => statusText() === "Execution succeeded");
    const branchHistory = await invoke<any[]>("engine_call", {
      method: "runs",
      payload: {},
    });
    const branchRun = branchHistory.find(
      (r) => r.workflow?.name === "UI branch smoke",
    );
    if (!branchRun) throw new Error("UI branch run not recorded");
    const ifId = ifNode.dataset.id!;
    const yesId = yesNode.dataset.id!;
    const noId = noNode.dataset.id!;
    const savedBranch = await invoke<any>("engine_call", {
      method: "get",
      payload: { id: branchRun.workflow_id },
    });
    const portTo = (to: string) =>
      savedBranch.connections.find((c: any) => c.from === ifId && c.to === to)
        ?.port;
    if (portTo(yesId) !== "true" || portTo(noId) !== "false")
      throw new Error("Connection ports were not persisted");
    const savedNode = (nid: string) =>
      savedBranch.nodes.find((n: any) => n.id === nid);
    if (
      savedNode(ifId)?.parameters?.left !== "go" ||
      savedNode(ifId)?.parameters?.equals !== "go"
    )
      throw new Error("Typed logic.if form values were not saved");
    if (
      savedNode(yesId)?.retry?.attempts !== 2 ||
      savedNode(yesId)?.retry?.backoff !== 0.1
    )
      throw new Error("Retry policy controls were not saved");
    if (savedBranch.settings?.timeout !== 45)
      throw new Error("Workflow timeout control was not saved");
    if (savedNode(noId)?.parameters?.value !== "took false branch")
      throw new Error("Advanced JSON parameters were not saved");
    if (
      branchRun.nodes[yesId]?.status !== "succeeded" ||
      branchRun.nodes[yesId]?.output !== "took true branch" ||
      branchRun.nodes[noId]?.status !== "skipped"
    )
      throw new Error("IF/ELSE execution did not follow the true branch");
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
          "desktop builds IF/ELSE by connecting labelled true/false handles; ports persist and execution takes the true branch while skipping false",
          "typed forms configure logic.if and data.set; retry attempts/backoff and workflow timeout controls persist; invalid Advanced JSON is explained inline and changes nothing",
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
