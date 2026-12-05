import { strict as assert } from "node:assert";
import { test } from "node:test";
import {
  addAlias,
  adoptHostId,
  emptyRegistry,
  findHostById,
  migrateRegistry,
  parseRegistry,
  rememberSelection,
  removeHost,
  resolveSavedPath,
  serializeRegistry,
  upsertHost,
} from "../src/hosts.ts";

const endpoint = (host) => ({ host });

function registryWith(hostId, hostName, address, credential = null) {
  const registry = emptyRegistry();
  upsertHost(
    registry,
    {
      host_id: hostId,
      client_id: `${hostId}-client`,
      host_name: hostName,
      address,
      endpoint: endpoint(`${hostId}.example:4787`),
      credential,
      workspaces: [{ id: "workspace-1", name: "project" }],
    },
    1_000,
  );
  return registry;
}

test("同じ host_id へ別アドレスで接続すると接続先とトークンを更新する", () => {
  const registry = registryWith("host-1", "workstation", "http://100.64.1.1:4747/", "old-token");
  upsertHost(
    registry,
    {
      host_id: "host-1",
      client_id: "host-1-client",
      host_name: "workstation",
      address: "http://100.64.2.2:4747/",
      endpoint: endpoint("100.64.2.2:4787"),
      credential: "new-token",
      workspaces: [{ id: "workspace-2", name: "project" }],
    },
    2_000,
  );

  assert.equal(registry.hosts.length, 1);
  const [host] = registry.hosts;
  assert.equal(host.address, "http://100.64.2.2:4747/");
  assert.equal(host.endpoint.host, "100.64.2.2:4787");
  assert.equal(host.credential, "new-token");
  assert.equal(host.updated_at, 2_000);
});

test("別の host_id は別の Host として残る", () => {
  const registry = registryWith("host-1", "workstation", "http://100.64.1.1:4747/");
  upsertHost(
    registry,
    {
      host_id: "host-2",
      client_id: "host-2-client",
      host_name: "laptop",
      address: "http://100.64.1.1:4747/",
      endpoint: endpoint("100.64.1.2:4787"),
      credential: "token-2",
      workspaces: [{ id: "workspace-1", name: "project" }],
    },
    2_000,
  );

  assert.deepEqual(
    registry.hosts.map((host) => host.host_id),
    ["host-1", "host-2"],
  );
});

test("新しいトークンを渡さない更新では保存済みのトークンを残す", () => {
  const registry = registryWith("host-1", "workstation", "http://127.0.0.1:4747/", "kept");
  upsertHost(
    registry,
    {
      host_id: "host-1",
      client_id: "host-1-client",
      host_name: "workstation",
      address: "http://127.0.0.1:4747/",
      endpoint: endpoint("127.0.0.1:4787"),
      credential: null,
      workspaces: [{ id: "workspace-1", name: "project" }],
    },
    3_000,
  );

  // 保存して読み直しても、再接続に使うトークンと端末 ID の組が残る。
  const [restored] = parseRegistry(serializeRegistry(registry)).hosts;
  assert.equal(restored.credential, "kept");
  assert.equal(restored.client_id, "host-1-client");
});

test("表示名の変更は旧名を alias として残す", () => {
  const registry = registryWith("host-1", "old-name", "http://127.0.0.1:4747/");
  upsertHost(
    registry,
    {
      host_id: "host-1",
      client_id: "host-1-client",
      host_name: "new-name",
      address: "http://127.0.0.1:4747/",
      endpoint: endpoint("127.0.0.1:4787"),
      credential: null,
      workspaces: [{ id: "workspace-1", name: "project" }],
    },
    10_000,
  );

  const resolved = resolveSavedPath(["old-name", "project"], registry, "/old-name/project");
  assert.equal(resolved.kind, "resolved");
  assert.equal(resolved.candidate.host.host_id, "host-1");
});

test("パスの選択は host_id 単位で引く", () => {
  const registry = registryWith("host-1", "workstation", "http://127.0.0.1:4747/");
  rememberSelection(registry, "/workstation/project", "host-1", "workspace-1");

  const resolved = resolveSavedPath([], registry, "/workstation/project/");
  assert.equal(resolved.kind, "resolved");
  assert.equal(resolved.candidate.workspace.id, "workspace-1");

  const trimmed = removeHost(registry, "host-1");
  assert.equal(resolveSavedPath([], trimmed, "/workstation/project").kind, "unresolved");
  assert.equal(trimmed.selections.length, 0);
});

test("壊れた保存値は項目単位で捨てる", () => {
  const parsed = parseRegistry(
    JSON.stringify({
      hosts: [
        { host_id: "host-1", host_name: "ok", address: "a", endpoint: endpoint("h:1"), credential: null, client_id: "client-1", workspaces: [] },
        { host_id: "", host_name: "empty id" },
        { host_id: "host-2" },
      ],
      aliases: [
        { kind: "host", host_id: "host-1", label: "old", created_at: Date.now() },
        { kind: "other" },
      ],
      selections: [{ path: "/a", host_id: "host-1", workspace_id: "w" }],
    }),
  );

  assert.deepEqual(
    parsed.hosts.map((host) => host.host_id),
    ["host-1"],
  );
  assert.equal(parsed.aliases.length, 1);
  assert.equal(parsed.selections.length, 1);
  assert.deepEqual(parseRegistry("not json"), emptyRegistry());
});

test("期限を過ぎた alias は読み込み時に捨てる", () => {
  const now = Date.now();
  const parsed = parseRegistry(
    JSON.stringify({
      hosts: [],
      aliases: [
        { kind: "host", host_id: "host-1", label: "fresh", created_at: now - 60_000 },
        {
          kind: "host",
          host_id: "host-1",
          label: "stale",
          created_at: now - 8 * 24 * 60 * 60 * 1000,
        },
      ],
      selections: [],
    }),
  );

  assert.deepEqual(
    parsed.aliases.map((alias) => alias.label),
    ["fresh"],
  );
});

test("仮の識別子で保存した Host を実際の host_id へ統合する", () => {
  const registry = emptyRegistry();
  upsertHost(
    registry,
    {
      host_id: "http://127.0.0.1:4747/",
      host_name: "workstation",
      address: "http://127.0.0.1:4747/",
      endpoint: endpoint("127.0.0.1:4787"),
      credential: "legacy-token",
      client_id: "client-1",
      workspaces: [{ id: "workspace-1", name: "project" }],
    },
    1_000,
  );
  rememberSelection(registry, "/workstation/project", "http://127.0.0.1:4747/", "workspace-1");
  addAlias(registry, "host", "http://127.0.0.1:4747/", undefined, "old-name", 1_000);

  adoptHostId(registry, "http://127.0.0.1:4747/", "host-1");

  assert.deepEqual(
    registry.hosts.map((host) => host.host_id),
    ["host-1"],
  );
  assert.equal(registry.selections[0].host_id, "host-1");
  assert.equal(registry.aliases[0].host_id, "host-1");
  assert.equal(registry.hosts[0].credential, "legacy-token");
});

test("旧 registry を host_id 単位へ移し、選択と alias を引き継ぐ", () => {
  const migrated = migrateRegistry(
    {
      hosts: [
        {
          url: "http://100.64.1.1:4747/",
          host_name: "workstation",
          host_id: "host-1",
          workspaces: [{ id: "workspace-1", name: "project" }],
          updated_at: 500,
        },
        {
          url: "http://100.64.1.9:4747/",
          host_name: "no-endpoint",
          workspaces: [],
          updated_at: 600,
        },
      ],
      aliases: [
        { kind: "host", host_url: "http://100.64.1.1:4747/", label: "old-name", created_at: Date.now() },
        { kind: "host", host_url: "http://100.64.1.9:4747/", label: "dropped", created_at: Date.now() },
      ],
      selections: [
        { path: "/workstation/project", host_url: "http://100.64.1.1:4747/", workspace_id: "workspace-1" },
      ],
    },
    (url) =>
      url === "http://100.64.1.1:4747/"
        ? { endpoint: endpoint("100.64.1.1:4787"), credential: "legacy-token", client_id: "legacy-client" }
        : null,
  );

  assert.deepEqual(
    migrated.hosts.map((host) => host.host_id),
    ["host-1"],
  );
  assert.equal(migrated.hosts[0].credential, "legacy-token");
  assert.equal(migrated.hosts[0].client_id, "legacy-client");
  assert.equal(migrated.hosts[0].endpoint.host, "100.64.1.1:4787");
  assert.deepEqual(
    migrated.aliases.map((alias) => alias.label),
    ["old-name"],
  );
  assert.equal(migrated.selections[0].host_id, "host-1");
  const reloaded = parseRegistry(serializeRegistry(migrated));
  assert.equal(reloaded.hosts[0].host_id, "host-1");
  assert.equal(reloaded.selections[0].path, "/workstation/project");
});
