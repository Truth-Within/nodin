import { invoke } from "@tauri-apps/api/core";
import { rpc } from "./api";
const pause = () => new Promise((r) => setTimeout(r, 100));
async function until(test: () => boolean) {
  for (let i = 0; i < 100; i++) {
    if (test()) return;
    await pause();
  }
  // Name the condition (and the last status line) so failures are actionable.
  throw new Error(
    `UI condition timed out: ${test.toString().slice(0, 160)} (status: ${
      document.querySelector('[role="status"]')?.textContent ?? ""
    })`,
  );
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
    // Wait for the workflow list itself (other selects also have options).
    await until(
      () => !!document.querySelector('select option[value="rust-hello"]'),
    );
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
    await rpc("save", {
      schemaVersion: 1,
      id: "smoke-approval",
      name: "Approval test",
      nodes: [
        { id: "approve", type: "flow.approval" },
        { id: "end", type: "data.set", parameters: { value: "approved" } },
      ],
      connections: [{ from: "approve", to: "end", port: "out" }],
    });
    await rpc("run", { id: "smoke-approval", input: null });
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
    const history = await rpc<unknown[]>("runs", {});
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
    // DE-3: an unsigned manifest needs explicit native consent; declining
    // installs nothing.
    await invoke("smoke_dialogs", { answers: [false] });
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Install integration")!
      .click();
    await until(() => statusText() === "Unsigned integration not installed");
    if ((await rpc<any[]>("plugins")).some((p: any) => p.id === "smoke-plugin"))
      throw new Error("Declined unsigned plugin was installed");
    await invoke("smoke_dialogs", { answers: [true] });
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Install integration")!
      .click();
    await until(() =>
      Array.from(document.querySelectorAll("button.library")).some(
        (b) => b.textContent === "plugin.smoke-plugin",
      ),
    );
    await rpc("save", {
      schemaVersion: 1,
      id: "plugin-smoke",
      name: "Plugin smoke",
      nodes: [{ id: "n", type: "plugin.smoke-plugin" }],
    });
    const pluginRun = await rpc<any>("run", {
      id: "plugin-smoke",
      input: null,
    });
    if (pluginRun.nodes.n.output !== 42)
      throw new Error("Installed plugin did not execute");
    // A plugin node gets a form generated from its registry schema.
    buttonNamed("Refresh").click();
    await until(() =>
      Array.from(select.options).some((o) => o.value === "plugin-smoke"),
    );
    setter.call(select, "plugin-smoke");
    select.dispatchEvent(new Event("change", { bubbles: true }));
    await until(() => canvasNodes().length === 1);
    clickElement(canvasNodes()[0]);
    await until(() => {
      try {
        return !!labelled("Value");
      } catch {
        return false;
      }
    });
    if (!document.body.textContent?.includes("Generated from the node type"))
      throw new Error("Plugin node has no schema-generated form");
    // Installed plugins are labelled with their trust state.
    if (
      !Array.from(document.querySelectorAll(".trust")).some(
        (t) => t.textContent === "Local unsigned, data only",
      )
    )
      throw new Error("Plugin trust label missing");
    // Removal asks first; declining keeps the plugin.
    await invoke("smoke_dialogs", { answers: [false] });
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Remove smoke-plugin")!
      .click();
    await until(() => statusText() === "Integration kept");
    await invoke("smoke_dialogs", { answers: [true] });
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === "Remove smoke-plugin")!
      .click();
    await until(
      () =>
        !Array.from(document.querySelectorAll("button.library")).some(
          (b) => b.textContent === "plugin.smoke-plugin",
        ),
    );
    const waiting = await rpc<any>("run", {
      id: "smoke-approval",
      input: null,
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
    const cancelledHistory = await rpc<any[]>("runs", {});
    if (
      cancelledHistory.find((r) => r.id === waiting.id)?.status !== "cancelled"
    )
      throw new Error("UI cancellation did not persist");
    const grants = await rpc<any[]>("file_grants", {});
    const root = grants.find((g) => g.workflow === "rust-hello")?.root;
    if (!root)
      throw new Error(
        "Filesystem smoke fixture requires a rust-hello folder grant",
      );
    // LF-10 injection test: script in the web view cannot reach a generic
    // engine bridge, and the scoped commands that grant access or delete
    // data refuse without a user's answer in the native dialog.
    let bridgeRefused = false;
    try {
      await invoke("engine_call", {
        method: "grant_files",
        payload: { id: "rust-hello", root, write: true },
      });
    } catch {
      bridgeRefused = true;
    }
    if (!bridgeRefused) throw new Error("engine_call is still reachable");
    for (const legacy of ["grant_files", "credential_grant", "delete"]) {
      let refused = false;
      try {
        await invoke(legacy, { id: "rust-hello", root, write: true });
      } catch {
        refused = true;
      }
      if (!refused) throw new Error("Unscoped command reachable: " + legacy);
    }
    await invoke("smoke_dialogs", { answers: [], folder: root });
    const injected = [
      await invoke<any>("grant_folder", {
        workflow: "rust-hello",
        alias: "injected",
        write: true,
      }),
      await invoke<any>("grant_http", {
        workflow: "rust-hello",
        origin: "https://attacker.invalid",
        methods: ["POST"],
      }),
      await invoke<any>("delete_workflow", { workflow: "rust-hello" }),
      await invoke<any>("plugin_remove", { id: "absent" }),
    ];
    if (!injected.every((r) => r?.cancelled === true))
      throw new Error("Unanswered confirmation did not decline");
    const afterInjection = await rpc<any[]>("grants", {
      workflow: "rust-hello",
    });
    if (
      afterInjection.some(
        (g) => g.alias === "injected" || g.alias === "https://attacker.invalid",
      ) ||
      !(await rpc<any[]>("list")).some((w) => w.id === "rust-hello")
    )
      throw new Error("Injected script changed access or data");
    // The editor library comes from the node registry.
    const catalog = await rpc<any[]>("node_catalog");
    const http = catalog.find((d) => d.id === "http.request@1");
    if (
      catalog.length < 13 ||
      http?.capabilities?.join(",") !== "net.http,credential.use"
    )
      throw new Error("Registry catalogue unavailable");
    await rpc("save", {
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
    const aliasInput = field<HTMLInputElement>("Folder alias");
    (aliasInput.closest("details") as HTMLDetailsElement).open = true;
    if (aliasInput.value !== "default")
      throw new Error("Folder alias should default to 'default'");
    aliasInput
      .closest("details")!
      .querySelector<HTMLInputElement>('input[type="checkbox"]')!
      .click();
    await pause();
    // Declining the native confirmation grants nothing.
    await invoke("smoke_dialogs", { answers: [false], folder: root });
    buttonNamed("Save, choose folder and grant access").click();
    await until(() => statusText() === "Folder access not granted");
    const ownFolderGrants = async () =>
      (await rpc<any[]>("file_grants", {})).filter(
        (g) => g.workflow === "smoke-files",
      );
    if ((await ownFolderGrants()).length !== 0)
      throw new Error("A declined confirmation granted folder access");
    await invoke("smoke_dialogs", { answers: [true], folder: root });
    buttonNamed("Save, choose folder and grant access").click();
    await until(
      () => statusText() === 'Folder access granted under the alias "default"',
    );
    const [folderGrant] = await ownFolderGrants();
    if (
      folderGrant?.root !== root ||
      !folderGrant.writable ||
      folderGrant.state !== "valid"
    )
      throw new Error("Folder grant not stored as confirmed");
    // A presentation-only edit (move and rename) keeps the grant valid.
    const filesDef = await rpc<any>("get", { id: "smoke-files" });
    filesDef.name = "Filesystem smoke (moved)";
    filesDef.nodes[0].position = { x: 321, y: 123 };
    await rpc("save", filesDef);
    if ((await ownFolderGrants())[0]?.state !== "valid")
      throw new Error("Moving or renaming invalidated the folder grant");
    // Changing what a node accesses invalidates it; restoring revalidates.
    filesDef.nodes[0].parameters.path = "elsewhere.txt";
    await rpc("save", filesDef);
    if ((await ownFolderGrants())[0]?.state !== "invalid")
      throw new Error("An access change did not invalidate the folder grant");
    filesDef.nodes[0].parameters.path = "desktop-created.txt";
    await rpc("save", filesDef);
    if ((await ownFolderGrants())[0]?.state !== "valid")
      throw new Error("Restoring the approved access did not revalidate");
    buttonNamed("Refresh").click();
    await until(
      () =>
        !!document.querySelector('[aria-label="Revoke folder access default"]'),
    );
    run.click();
    await until(
      () =>
        document.querySelector('[role="status"]')?.textContent ===
        "Execution succeeded",
    );
    document
      .querySelector<HTMLButtonElement>(
        '[aria-label="Revoke folder access default"]',
      )!
      .click();
    await until(
      () =>
        document.querySelector('[role="status"]')?.textContent ===
        "Folder grant revoked",
    );
    const httpGrants = await rpc<any[]>("http_grants", {});
    const origin = httpGrants.find((g) => g.workflow === "rust-hello")?.origin;
    if (!origin)
      throw new Error("HTTP smoke requires a rust-hello origin grant");
    await rpc("save", {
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
    await invoke("smoke_dialogs", { answers: [false] });
    buttonNamed("Save and grant HTTP access").click();
    await until(() => statusText() === "HTTP access not granted");
    await invoke("smoke_dialogs", { answers: [true] });
    buttonNamed("Save and grant HTTP access").click();
    await until(() => statusText() === "HTTP access granted to this workflow");
    run.click();
    await until(
      () =>
        document.querySelector('[role="status"]')?.textContent ===
        "Execution succeeded",
    );
    const httpHistory = await rpc<any[]>("runs", {});
    const httpRun = httpHistory.find((r) => r.workflow_id === "smoke-http");
    if (httpRun?.nodes?.request?.output?.json?.nodin !== "http-smoke")
      throw new Error("Desktop HTTP response mismatch");
    await until(
      () =>
        !!document.querySelector(`[aria-label="Revoke HTTP access ${origin}"]`),
    );
    document
      .querySelector<HTMLButtonElement>(
        `[aria-label="Revoke HTTP access ${origin}"]`,
      )!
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
    await invoke("smoke_dialogs", { answers: [true] });
    buttonNamed(`Grant ${credentialId} to workflow`).click();
    await until(() => statusText() === "Credential granted to this workflow");
    Array.from(document.querySelectorAll("button"))
      .find((b) => b.textContent === `Revoke credential ${credentialId}`)!
      .click();
    await until(
      () =>
        document.querySelector('[role="status"]')?.textContent ===
        "Credential access revoked",
    );
    await invoke("smoke_dialogs", { answers: [false] });
    buttonNamed(`Delete credential ${credentialId}`).click();
    await until(() => statusText() === "Credential kept");
    await invoke("smoke_dialogs", { answers: [true] });
    buttonNamed(`Delete credential ${credentialId}`).click();
    await until(() => statusText() === "Credential deleted");
    pendingCredential = null;
    await rpc("save", {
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
    });
    const failedRun = await rpc<any>("run", {
      id: "smoke-recovery",
      input: null,
    });
    if (failedRun.status !== "failed")
      throw new Error("Recovery fixture should fail without a grant");
    await invoke("smoke_dialogs", { answers: [true], folder: root });
    await invoke("grant_folder", {
      workflow: "smoke-recovery",
      alias: "default",
      write: false,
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
    const recoveredHistory = await rpc<any[]>("runs", {});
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
    if (ports.join(",") !== "true,false,out,error")
      throw new Error("logic.if ports missing: " + ports.join(","));
    const plainPorts = Array.from(
      yesNode.querySelectorAll<HTMLElement>(".react-flow__handle.source"),
    ).map((h) => h.dataset.port);
    if (plainPorts.join(",") !== "out,error")
      throw new Error("Plain nodes must expose out and error outputs");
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
    const branchHistory = await rpc<any[]>("runs", {});
    const branchRun = branchHistory.find(
      (r) => r.workflow?.name === "UI branch smoke",
    );
    if (!branchRun) throw new Error("UI branch run not recorded");
    const ifId = ifNode.dataset.id!;
    const yesId = yesNode.dataset.id!;
    const noId = noNode.dataset.id!;
    const savedBranch = await rpc<any>("get", { id: branchRun.workflow_id });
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
    // Execution inspector: run statuses on the canvas, read-only details.
    const nodeCard = (nid: string) =>
      document.querySelector<HTMLElement>(`.nodin-node[data-node-id="${nid}"]`);
    await until(
      () =>
        !!nodeCard(yesId)?.classList.contains("status-succeeded") &&
        !!nodeCard(noId)?.classList.contains("status-skipped"),
    );
    const dirtyText = () => document.querySelector(".dirty")?.textContent ?? "";
    if (dirtyText() !== "") throw new Error("Saved workflow reported unsaved");
    const runItem = (rid: string) =>
      document.querySelector<HTMLButtonElement>(
        `button.run-item[data-run-id="${rid}"]`,
      );
    const detailFor = (rid: string) =>
      document.querySelector(`.run-detail[data-run-id="${rid}"]`);
    const versionsBefore = JSON.stringify(savedBranch);
    const otherRun = branchHistory.find((r) => r.workflow_id === "rust-hello");
    if (!otherRun) throw new Error("Expected an earlier rust-hello run");
    await until(() => !!runItem(otherRun.id));
    runItem(otherRun.id)!.click();
    await until(() => !!detailFor(otherRun.id));
    if (document.querySelector(".nodin-node[data-status]"))
      throw new Error("Another workflow's run must not colour the canvas");
    const detailRows = Array.from(
      detailFor(otherRun.id)!.querySelectorAll("tbody tr"),
    ).map((tr) => (tr as HTMLElement).dataset.nodeId);
    if (
      [...detailRows].sort().join(",") !==
      Object.keys(otherRun.nodes).sort().join(",")
    )
      throw new Error("Run details missing nodes: " + detailRows.join(","));
    runItem(branchRun.id)!.click();
    await until(
      () =>
        !!detailFor(branchRun.id) &&
        !!nodeCard(noId)?.classList.contains("status-skipped"),
    );
    if (
      !detailFor(branchRun.id)!.querySelector(
        `tr[data-node-id="${noId}"] .status-skipped`,
      )
    )
      throw new Error("Run details do not show the skipped branch");
    const afterInspect = await rpc<any>("get", { id: branchRun.workflow_id });
    if (JSON.stringify(afterInspect) !== versionsBefore || dirtyText() !== "")
      throw new Error("Inspecting runs changed the workflow");
    // Inspector approval and cancellation controls.
    for (const decision of ["approve", "cancel"]) {
      const pending = await rpc<any>("run", {
        id: "smoke-approval",
        input: null,
      });
      buttonNamed("Refresh").click();
      await until(() => !!runItem(pending.id));
      runItem(pending.id)!.click();
      await until(() => !!detailFor(pending.id));
      if (decision === "approve") {
        buttonNamed("Approve selected execution").click();
        await until(() => statusText() === "Execution succeeded");
      } else {
        buttonNamed("Cancel selected execution").click();
        await until(() => statusText() === "Cancellation requested");
      }
      const expected = decision === "approve" ? "succeeded" : "cancelled";
      await until(
        () => !!detailFor(pending.id)?.querySelector(`h3 .status-${expected}`),
      );
    }
    runItem(branchRun.id)!.click();
    await until(() => !!detailFor(branchRun.id));
    // Unsaved-change protection.
    setField(field<HTMLInputElement>("Workflow name"), "UI branch edited");
    await until(() => dirtyText() === "Unsaved changes");
    buttonNamed("New").click();
    await until(() => !!document.querySelector('[role="alertdialog"]'));
    buttonNamed("Keep editing").click();
    await until(() => !document.querySelector('[role="alertdialog"]'));
    if (
      canvasNodes().length !== 3 ||
      field<HTMLInputElement>("Workflow name").value !== "UI branch edited"
    )
      throw new Error("Keep editing lost the unsaved edits");
    setField(select, "rust-hello");
    await pause();
    if (!document.querySelector('[role="alertdialog"]'))
      throw new Error("Opening a workflow did not ask about unsaved edits");
    buttonNamed("Keep editing").click();
    await pause();
    if (select.value !== branchRun.workflow_id)
      throw new Error("Workflow selector moved although opening was cancelled");
    buttonNamed("New").click();
    await until(() => !!document.querySelector('[role="alertdialog"]'));
    buttonNamed("Discard changes").click();
    await until(() => canvasNodes().length === 0 && dirtyText() === "");
    setField(select, branchRun.workflow_id);
    await until(
      () =>
        canvasNodes().length === 3 &&
        field<HTMLInputElement>("Workflow name").value === "UI branch smoke",
    );
    if (dirtyText() !== "") throw new Error("Reopened workflow marked unsaved");
    // Validation before save: the engine's message is shown, nothing saved.
    clickElement(nodeCard(yesId)!);
    await until(() => {
      try {
        return labelled<HTMLInputElement>("Attempts").value === "2";
      } catch {
        return false;
      }
    });
    setField(labelled<HTMLInputElement>("Attempts"), "11");
    await until(() => dirtyText() === "Unsaved changes");
    buttonNamed("Save").click();
    await until(
      () =>
        document
          .querySelector(".banner.error")
          ?.textContent?.includes("Invalid retry policy") ?? false,
    );
    if (statusText() !== "Not saved: the workflow is not valid")
      throw new Error("Validation failure not reported: " + statusText());
    const unchanged = await rpc<any>("get", { id: branchRun.workflow_id });
    if (JSON.stringify(unchanged) !== versionsBefore)
      throw new Error("An invalid workflow was saved");
    setField(labelled<HTMLInputElement>("Attempts"), "2");
    await until(() => dirtyText() === "");
    buttonNamed("Validate").click();
    await until(
      () =>
        statusText().startsWith("Workflow is valid") &&
        !document.querySelector(".banner.error"),
    );
    // Safe deletion: grants and versions go, execution history stays.
    await invoke("smoke_dialogs", { answers: [true, true], folder: root });
    await invoke("grant_folder", {
      workflow: branchRun.workflow_id,
      alias: "default",
      write: false,
    });
    await invoke("grant_http", {
      workflow: branchRun.workflow_id,
      origin: "https://example.invalid",
      methods: ["GET"],
    });
    buttonNamed("Refresh").click();
    await pause();
    await invoke("smoke_dialogs", { answers: [false] });
    buttonNamed("Delete").click();
    await until(() => statusText() === '"UI branch smoke" was not deleted');
    if (
      !(await rpc<any[]>("list", {})).some(
        (w) => w.id === branchRun.workflow_id,
      )
    )
      throw new Error("A declined confirmation deleted the workflow");
    await invoke("smoke_dialogs", { answers: [true] });
    buttonNamed("Delete").click();
    await until(() => statusText().startsWith('Deleted "UI branch smoke"'));
    if (!statusText().includes("grants revoked (folders 1, HTTP 1"))
      throw new Error("Deletion summary wrong: " + statusText());
    const afterDelete = {
      list: await rpc<any[]>("list", {}),
      files: await rpc<any[]>("file_grants", {}),
      http: await rpc<any[]>("http_grants", {}),
      runs: await rpc<any[]>("runs", {}),
    };
    const gone = (rows: any[], key: string) =>
      !rows.some((r) => r[key] === branchRun.workflow_id);
    if (
      !gone(afterDelete.list, "id") ||
      !gone(afterDelete.files, "workflow") ||
      !gone(afterDelete.http, "workflow")
    )
      throw new Error("Deletion left the workflow or its grants behind");
    if (!afterDelete.runs.some((r) => r.id === branchRun.id))
      throw new Error("Deletion removed execution history");
    if (
      !Array.from(select.options).every(
        (o) => o.value !== branchRun.workflow_id,
      ) ||
      canvasNodes().length !== 0
    )
      throw new Error("Editor still shows the deleted workflow");
    await until(() => !!runItem(branchRun.id));
    // Grants and audit are visible through the shared engine.
    const audit = await rpc<any[]>("audit", { limit: 500 });
    for (const action of [
      "grant.created",
      "grant.revoked",
      "grant.invalidated",
      "grant.revalidated",
      "workflow.deleted",
    ])
      if (!audit.some((e) => e.action === action && e.actor === "desktop"))
        throw new Error("Missing desktop audit event " + action);
    // Live refresh: a waiting run approved outside the UI updates by itself.
    const live = await rpc<any>("run", { id: "smoke-approval", input: null });
    buttonNamed("Refresh").click();
    await until(
      () => !!runItem(live.id)?.classList.contains("status-waiting_approval"),
    );
    await rpc("approve", { id: live.id });
    await until(
      () => !!runItem(live.id)?.classList.contains("status-succeeded"),
    );
    // Milestone D: dynamic ports, control-flow forms, expression preview,
    // node timeout, a control-flow run and resuming a durable wait.
    buttonNamed("New").click();
    await until(() => canvasNodes().length === 0);
    if (labelled<HTMLSelectElement>("Expression language").value !== "2")
      throw new Error("New workflows must default to expression language 2");
    setField(field<HTMLInputElement>("Workflow name"), "D forms smoke");
    for (const kind of ["logic.if@2", "logic.switch", "flow.loop", "data.set"])
      Array.from(document.querySelectorAll<HTMLButtonElement>("button.library"))
        .find((b) => b.textContent === kind)!
        .click();
    await until(() => canvasNodes().length === 4);
    const portsOf = (n: HTMLElement) =>
      Array.from(n.querySelectorAll<HTMLElement>(".react-flow__handle.source"))
        .map((h) => h.dataset.port)
        .join(",");
    const [cond, sw, lp, leaf] = canvasNodes();
    if (portsOf(sw) !== "out,first,default,error")
      throw new Error("Switch ports: " + portsOf(sw));
    if (portsOf(lp) !== "body,done,error")
      throw new Error("Loop ports: " + portsOf(lp));
    const ready = (label: string) => () => {
      try {
        return !!labelled(label);
      } catch {
        return false;
      }
    };
    // Condition builder (logic.if@2): one condition, operator and JSON value.
    clickElement(cond);
    await until(ready("Operator"));
    setField(labelled<HTMLInputElement>("Value"), "{{input.n}}");
    setField(labelled<HTMLSelectElement>("Operator"), "gt");
    setField(field<HTMLSelectElement>("Compared with format"), "json");
    await pause();
    setField(labelled<HTMLTextAreaElement>("Compared with"), "5");
    // Switch form: renaming a case renames its output on the canvas.
    clickElement(sw);
    await until(ready("Output name"));
    setField(labelled<HTMLInputElement>("Output name"), "big");
    await until(() => portsOf(canvasNodes()[1]) === "out,big,default,error");
    await connectHandles(canvasNodes()[1], "big", leaf);
    await connectHandles(cond, "error", lp);
    const dLabels = Array.from(
      document.querySelectorAll(".react-flow__edge-text"),
    ).map((t) => t.textContent);
    if (!dLabels.includes("big") || !dLabels.includes("on error"))
      throw new Error("Case/error edge labels missing: " + dLabels.join(","));
    // Loop form and node timeout.
    clickElement(lp);
    await until(ready("Iteration limit"));
    setField(labelled<HTMLInputElement>("Iteration limit"), "50");
    clickElement(leaf);
    await until(ready("Timeout seconds"));
    setField(labelled<HTMLInputElement>("Timeout seconds"), "5");
    // Expression preview is evaluated by the engine, and is pure.
    const result = () =>
      document.querySelector('[data-testid="expression-result"]');
    setField(
      labelled<HTMLInputElement>("Expression (without {{ }})"),
      'upper(input.name) + "!"',
    );
    setField(
      labelled<HTMLTextAreaElement>(
        "Sample data (JSON with input, nodes, vars)",
      ),
      '{"input": {"name": "ada"}}',
    );
    buttonNamed("Evaluate").click();
    await until(() => result()?.textContent?.trim() === '"ADA!"');
    setField(
      labelled<HTMLInputElement>("Expression (without {{ }})"),
      'readFile("/etc/passwd")',
    );
    buttonNamed("Evaluate").click();
    await until(
      () =>
        result()?.getAttribute("role") === "alert" &&
        !!result()?.textContent?.includes("unknown function"),
    );
    buttonNamed("Save").click();
    await until(() => statusText().startsWith("Saved version"));
    const dSaved = await rpc<any>("list", {}).then((ws: any[]) =>
      rpc<any>("get", { id: ws.find((w) => w.name === "D forms smoke").id }),
    );
    const dNode = (kind: string) =>
      dSaved.nodes.find((n: any) => n.type === kind);
    const condition = dNode("logic.if@2")?.parameters?.conditions?.[0];
    if (
      dSaved.settings?.expressionLanguage !== 2 ||
      condition?.left !== "{{input.n}}" ||
      condition?.operator !== "gt" ||
      condition?.right !== 5 ||
      dNode("logic.switch")?.parameters?.cases?.[0]?.port !== "big" ||
      dNode("flow.loop")?.parameters?.maxIterations !== 50 ||
      dNode("data.set")?.timeout !== 5 ||
      !dSaved.connections.some((c: any) => c.port === "big") ||
      !dSaved.connections.some((c: any) => c.port === "error")
    )
      throw new Error("D forms were not saved: " + JSON.stringify(dSaved));
    // A control-flow workflow runs from the editor: loop, switch, merge,
    // variable, error port and a sub-workflow.
    await rpc("save", {
      schemaVersion: 1,
      id: "smoke-d-child",
      name: "D child",
      settings: { expressionLanguage: 2 },
      nodes: [
        {
          id: "double",
          type: "data.set",
          parameters: { value: "{{ input * 2 }}" },
        },
      ],
      connections: [],
    });
    await rpc("save", {
      schemaVersion: 1,
      id: "smoke-d-flow",
      name: "D flow",
      settings: { expressionLanguage: 2 },
      nodes: [
        { id: "each", type: "flow.loop", parameters: { items: [1, 2, 3] } },
        {
          id: "call",
          type: "flow.subworkflow",
          parameters: { workflow: "smoke-d-child" },
        },
        {
          id: "kind",
          type: "logic.switch",
          parameters: {
            value: "{{ sum(input) }}",
            cases: [
              {
                port: "big",
                condition: {
                  left: "{{ sum(input) }}",
                  operator: "gt",
                  right: 10,
                },
              },
            ],
          },
        },
        {
          id: "big",
          type: "data.setVariable",
          parameters: { name: "label", value: '{{ "big " + sum(input) }}' },
        },
        {
          id: "boom",
          type: "flow.fail",
          parameters: { message: "handled", retryable: false },
        },
        {
          id: "rescued",
          type: "data.set",
          parameters: { value: "{{ input.error }}" },
        },
        { id: "join", type: "flow.merge", parameters: { mode: "waitAll" } },
        {
          id: "gate",
          type: "logic.if@2",
          parameters: {
            combinator: "and",
            conditions: [
              { left: "{{ len(keys(input)) }}", operator: "equals", right: 2 },
              {
                combinator: "or",
                conditions: [
                  {
                    left: "{{ input.big }}",
                    operator: "startsWith",
                    right: "big",
                  },
                  { left: "{{ input.big }}", operator: "isEmpty" },
                ],
              },
            ],
          },
        },
        { id: "two", type: "data.set", parameters: { value: "two inputs" } },
        { id: "notTwo", type: "data.set", parameters: { value: "other" } },
      ],
      connections: [
        { from: "each", to: "call", port: "body" },
        { from: "each", to: "kind", port: "done" },
        { from: "kind", to: "big", port: "big" },
        { from: "kind", to: "boom", port: "out" },
        { from: "boom", to: "rescued", port: "error" },
        { from: "big", to: "join", port: "out" },
        { from: "rescued", to: "join", port: "out" },
        { from: "join", to: "gate", port: "out" },
        { from: "gate", to: "two", port: "true" },
        { from: "gate", to: "notTwo", port: "false" },
      ],
    });
    buttonNamed("Refresh").click();
    await until(() =>
      Array.from(select.options).some((o) => o.value === "smoke-d-flow"),
    );
    setField(select, "smoke-d-flow");
    await until(() => canvasNodes().length === 10);
    buttonNamed("Run workflow").click();
    await until(() => statusText() === "Execution succeeded");
    const dRun = (await rpc<any[]>("runs", {})).find(
      (r) => r.workflow_id === "smoke-d-flow",
    );
    if (
      JSON.stringify(dRun?.nodes?.join?.output) !==
        JSON.stringify({ big: "big 12", rescued: "handled" }) ||
      dRun?.nodes?.boom?.handled !== true ||
      dRun?.nodes?.two?.output !== "two inputs" ||
      dRun?.nodes?.notTwo?.status !== "skipped" ||
      JSON.stringify(dRun?.nodes?.each?.output) !== "[2,4,6]"
    )
      throw new Error("D control-flow run: " + JSON.stringify(dRun?.nodes));
    // A durable event wait is resumed from the execution inspector.
    await rpc("save", {
      schemaVersion: 1,
      id: "smoke-d-wait",
      name: "D wait",
      settings: { expressionLanguage: 2 },
      nodes: [
        {
          id: "hold",
          type: "flow.wait",
          parameters: { mode: "event", event: "smoke.go" },
        },
        {
          id: "after",
          type: "data.set",
          parameters: { value: '{{ "got " + input.ok }}' },
        },
      ],
      connections: [{ from: "hold", to: "after", port: "out" }],
    });
    const dWait = await rpc<any>("run", { id: "smoke-d-wait", input: null });
    if (dWait.status !== "waiting_event")
      throw new Error("Wait did not pause: " + dWait.status);
    buttonNamed("Refresh").click();
    await until(() => !!runItem(dWait.id));
    runItem(dWait.id)!.click();
    await until(
      () =>
        !!detailFor(dWait.id)
          ?.querySelector('[data-testid="wait-summary"]')
          ?.textContent?.includes("smoke.go"),
    );
    buttonNamed("Resume wait").click();
    await until(
      () => !!document.querySelector('[aria-label="Resume waiting execution"]'),
    );
    setField(field<HTMLTextAreaElement>("Wait payload JSON"), '{"ok": "yes"}');
    document
      .querySelector<HTMLButtonElement>(
        '[aria-label="Resume waiting execution"] button.primary',
      )!
      .click();
    await until(
      () => !!detailFor(dWait.id)?.querySelector("h3 .status-succeeded"),
    );
    const resumedWait = await rpc<any>("run_get", { id: dWait.id });
    if (
      resumedWait.nodes?.after?.output !== "got yes" ||
      resumedWait.waits?.length !== 1 ||
      JSON.stringify(resumedWait).includes("waitToken")
    )
      throw new Error("Wait resume: " + JSON.stringify(resumedWait));
    // Deleting connected canvas nodes asks first; Cancel keeps them.
    buttonNamed("New").click();
    await until(() => canvasNodes().length === 0);
    for (const kind of ["data.set", "data.set"])
      Array.from(document.querySelectorAll<HTMLButtonElement>("button.library"))
        .find((b) => b.textContent === kind)!
        .click();
    await until(() => canvasNodes().length === 2);
    const [first, second] = canvasNodes();
    await connectHandles(first, "out", second);
    clickElement(first);
    await pause();
    first.dispatchEvent(
      new KeyboardEvent("keydown", {
        key: "Delete",
        code: "Delete",
        bubbles: true,
      }),
    );
    await until(() => !!document.querySelector('[role="alertdialog"]'));
    // Focus stays trapped inside the dialog.
    const dialog = document.querySelector<HTMLElement>('[role="alertdialog"]')!;
    const focusables = Array.from(
      dialog.querySelectorAll<HTMLElement>("button"),
    );
    focusables[focusables.length - 1].focus();
    document.activeElement!.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Tab", bubbles: true }),
    );
    await pause();
    if (!dialog.contains(document.activeElement))
      throw new Error("Focus escaped the confirmation dialog");
    document.activeElement!.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
    );
    await until(() => !document.querySelector('[role="alertdialog"]'));
    if (canvasNodes().length !== 2)
      throw new Error("Cancelled node deletion removed nodes");
    // Closing with unsaved changes asks; declining keeps the window open.
    await until(() => dirtyText() === "Unsaved changes");
    await pause();
    await invoke("smoke_dialogs", { answers: [false] });
    const closed = await invoke<any>("smoke_request_close");
    if (!closed.open || closed.prompts !== 1)
      throw new Error("Close guard did not ask: " + JSON.stringify(closed));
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
          "desktop installs declarative plugin only after native consent for an unsigned manifest (declining installs nothing) and refreshes node library",
          "installed plugin executes through shared Rust engine",
          "desktop removes plugin and refreshes node library",
          "desktop cancels waiting execution and persists cancelled status",
          "desktop grants a folder, creates a file, and revokes access",
          "desktop grants HTTP access, requests a real server, inspects JSON and revokes access",
          "desktop stores disposable native credential, clears input, grants and revokes access; cleanup deletes entry",
          "desktop presents recovery review and resumes failed run with persisted recovery history",
          "desktop builds IF/ELSE by connecting labelled true/false handles; ports persist and execution takes the true branch while skipping false",
          "typed forms configure logic.if and data.set; retry attempts/backoff and workflow timeout controls persist; invalid Advanced JSON is explained inline and changes nothing",
          "execution inspector colours the canvas only for the edited workflow, lists node details read-only, and inspecting never changes the workflow",
          "inspector approves and cancels a waiting execution",
          "unsaved edits prompt before New or opening another workflow; Keep editing preserves them, Discard replaces them",
          "save validates through the engine first: an invalid retry policy shows the engine error and nothing is saved",
          "delete asks for native confirmation (declining keeps it), removes the workflow and its folder and HTTP grants, and keeps execution history",
          "folder grants use the native picker and confirmation; declining grants nothing; folder alias defaults to 'default'",
          "moving or renaming a node keeps its grant valid; changing its access invalidates it; restoring the approved access revalidates it",
          "HTTP and credential grants and credential deletion require native confirmation; declining changes nothing",
          "grant, revoke, invalidation, revalidation and deletion are recorded in the append-only audit log with actor desktop",
          "deleting connected nodes asks first; focus is trapped in the dialog and Escape cancels",
          "closing with unsaved changes asks through the close guard and declining keeps the window open",
          "execution history refreshes live while a run is waiting, without pressing Refresh",
          "no generic engine bridge: engine_call and the old grant/delete commands are unreachable; unanswered native confirmations decline, so injected script cannot grant access or delete data",
          "plugins show their trust label; removing a plugin needs native confirmation and declining keeps it",
          "the editor reads the node registry catalogue with capability declarations",
          "a plugin node gets a parameter form generated from its registry schema",
          "new workflows default to expression language 2; every node shows an error output, a switch one output per case (renaming a case renames its output) and a loop each-item/done outputs",
          "the condition builder, switch, loop and node timeout forms persist their parameters and case/error connections",
          "the expression preview evaluates in the Rust engine and refuses functions outside the pure library",
          "a loop, sub-workflow, switch, variable, handled error port, merge and an IF with operators and a nested or-group run from the editor",
          "a durable event wait is resumed with a payload from the execution inspector; the stored record never holds the wait token",
        ],
      },
    });
  } catch (e) {
    if (pendingCredential) {
      try {
        await invoke("smoke_dialogs", { answers: [true] });
        await invoke("delete_credential", { id: pendingCredential });
      } catch {
        /* report original failure */
      }
    }
    await invoke("smoke_finish", {
      report: { passed: false, error: String(e) },
    });
  }
}
