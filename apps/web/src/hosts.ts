/**
 * Web が保存する Host の一覧。
 *
 * 接続と認証の情報は「開いたページ URL」ではなく `host_id` 単位で持つ。同じ Host へ
 * 別のアドレス（LAN・Tailscale・ドメイン）で接続した場合は、その 1 件を更新する。
 */

export type WorkspaceChoice = { id: string; name: string };

export type HostEndpoint = {
  /** WebSocket の `host:port`。 */
  host: string;
};

export type SavedHost = {
  /** Host の内部識別子。再接続と保存の単位。 */
  host_id: string;
  /** 利用者へ表示する名前。 */
  host_name: string;
  /** ページを配信している URL（同一 origin の公開入口）。 */
  address: string;
  /** WebSocket の接続先。 */
  endpoint: HostEndpoint;
  /** 保存済みの端末トークン。JSON 文字列のまま保持する。 */
  credential: string | null;
  /** 端末 ID。credential はこの ID に紐付くため Host ごとに持つ。 */
  client_id: string;
  workspaces: WorkspaceChoice[];
  updated_at: number;
};

export type AliasEntry = {
  kind: "host" | "workspace";
  host_id: string;
  workspace_id?: string;
  label: string;
  created_at: number;
};

export type PathSelection = {
  path: string;
  host_id: string;
  workspace_id: string;
};

export type Registry = {
  hosts: SavedHost[];
  aliases: AliasEntry[];
  selections: PathSelection[];
};

/** 改名時の旧ラベルを解決する期間。 */
const ALIAS_RETENTION_MS = 7 * 24 * 60 * 60 * 1000;

export function emptyRegistry(): Registry {
  return { hosts: [], aliases: [], selections: [] };
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null;
}

function isWorkspaceChoice(value: unknown): value is WorkspaceChoice {
  return isRecord(value) && typeof value.id === "string" && typeof value.name === "string";
}

function isEndpoint(value: unknown): value is HostEndpoint {
  return isRecord(value) && typeof value.host === "string";
}

function isSavedHost(value: unknown): value is SavedHost {
  return (
    isRecord(value) &&
    typeof value.host_id === "string" &&
    value.host_id !== "" &&
    typeof value.host_name === "string" &&
    typeof value.address === "string" &&
    typeof value.client_id === "string" &&
    value.client_id !== "" &&
    isEndpoint(value.endpoint) &&
    (value.credential === null || typeof value.credential === "string") &&
    Array.isArray(value.workspaces) &&
    value.workspaces.every(isWorkspaceChoice)
  );
}

function isAlias(value: unknown): value is AliasEntry {
  return (
    isRecord(value) &&
    (value.kind === "host" || value.kind === "workspace") &&
    typeof value.host_id === "string" &&
    typeof value.label === "string"
  );
}

function isSelection(value: unknown): value is PathSelection {
  return (
    isRecord(value) &&
    typeof value.path === "string" &&
    typeof value.host_id === "string" &&
    typeof value.workspace_id === "string"
  );
}

/** 保存値を読む。形が崩れている項目だけを捨て、接続全体は失わない。 */
export function parseRegistry(raw: string | null): Registry {
  const registry = parseStoredRegistry(raw);
  // 期限を過ぎた alias は読み込み時点で捨て、旧名から別の Host へ繋がない。
  pruneAliases(registry, Date.now());
  return registry;
}

function parseStoredRegistry(raw: string | null): Registry {
  if (raw === null) {
    return emptyRegistry();
  }
  let value: unknown;
  try {
    value = JSON.parse(raw);
  } catch {
    return emptyRegistry();
  }
  if (!isRecord(value)) {
    return emptyRegistry();
  }
  return {
    hosts: Array.isArray(value.hosts) ? value.hosts.filter(isSavedHost) : [],
    aliases: Array.isArray(value.aliases) ? value.aliases.filter(isAlias) : [],
    selections: Array.isArray(value.selections) ? value.selections.filter(isSelection) : [],
  };
}

export function serializeRegistry(registry: Registry): string {
  return JSON.stringify(registry);
}

/** 表示用の名前。空なら Host とみなす。 */
export function displayHostName(host: SavedHost): string {
  const name = host.host_name.trim();
  return name === "" ? "Host" : name;
}

export function findHostById(registry: Registry, hostId: string): SavedHost | undefined {
  return registry.hosts.find((host) => host.host_id === hostId);
}

function normalizeLabel(value: string): string {
  return value.trim().normalize("NFC").toLocaleLowerCase();
}

export function addAlias(
  registry: Registry,
  kind: AliasEntry["kind"],
  hostId: string,
  workspaceId: string | undefined,
  label: string,
  now: number,
): void {
  const trimmed = label.trim();
  if (trimmed === "") {
    return;
  }
  const exists = registry.aliases.some(
    (alias) =>
      alias.kind === kind &&
      alias.host_id === hostId &&
      alias.workspace_id === workspaceId &&
      normalizeLabel(alias.label) === normalizeLabel(trimmed),
  );
  if (!exists) {
    registry.aliases.push({
      kind,
      host_id: hostId,
      workspace_id: workspaceId,
      label: trimmed,
      created_at: now,
    });
  }
}

/** 期限を過ぎた alias は捨てる。古い名前から別の Host へ誤って繋がないため。 */
export function pruneAliases(registry: Registry, now: number): void {
  const cutoff = now - ALIAS_RETENTION_MS;
  registry.aliases = registry.aliases.filter((alias) => alias.created_at >= cutoff);
}

export type HostUpdate = {
  host_id: string;
  host_name: string;
  address: string;
  endpoint: HostEndpoint;
  credential: string | null;
  client_id: string;
  workspaces: WorkspaceChoice[];
};

/**
 * 1 件を登録・更新する。
 *
 * 同じ `host_id` の項目があれば、接続先・トークン・Workspace をまとめて差し替える。
 * 改名されていれば旧ラベルを alias として残す。
 */
export function upsertHost(registry: Registry, update: HostUpdate, now: number): Registry {
  const previous = findHostById(registry, update.host_id);
  if (
    previous !== undefined &&
    previous.host_name.trim() !== "" &&
    update.host_name.trim() !== "" &&
    normalizeLabel(previous.host_name) !== normalizeLabel(update.host_name)
  ) {
    addAlias(registry, "host", update.host_id, undefined, previous.host_name, now);
  }
  if (previous !== undefined) {
    for (const workspace of previous.workspaces) {
      const current = update.workspaces.find((choice) => choice.id === workspace.id);
      if (
        current !== undefined &&
        workspace.name.trim() !== "" &&
        current.name.trim() !== "" &&
        normalizeLabel(workspace.name) !== normalizeLabel(current.name)
      ) {
        addAlias(registry, "workspace", update.host_id, workspace.id, workspace.name, now);
      }
    }
  }
  pruneAliases(registry, now);
  const entry: SavedHost = {
    host_id: update.host_id,
    host_name: update.host_name,
    address: update.address,
    endpoint: update.endpoint,
    credential: update.credential ?? previous?.credential ?? null,
    client_id: update.client_id,
    workspaces: update.workspaces,
    updated_at: now,
  };
  registry.hosts = registry.hosts.filter((host) => host.host_id !== update.host_id);
  registry.hosts.push(entry);
  return registry;
}

/**
 * 仮の識別子で保存した 1 件を、実際の `host_id` へ付け替える。
 *
 * `host_id` を持たない旧形式は URL を仮の識別子にするため、実際の `host_id` が
 * 分かった時点で alias と選択もまとめて移し、同じ Host を二重に残さない。
 */
export function adoptHostId(registry: Registry, provisional: string | null, hostId: string): void {
  if (provisional === null || provisional === hostId) {
    return;
  }
  const entry = registry.hosts.find((host) => host.host_id === provisional);
  if (entry === undefined) {
    return;
  }
  entry.host_id = hostId;
  for (const alias of registry.aliases) {
    if (alias.host_id === provisional) {
      alias.host_id = hostId;
    }
  }
  for (const selection of registry.selections) {
    if (selection.host_id === provisional) {
      selection.host_id = hostId;
    }
  }
}

/** 1 件を消す。同じ `host_id` を指す選択と alias も一緒に消す。 */
export function removeHost(registry: Registry, hostId: string): Registry {
  return {
    hosts: registry.hosts.filter((host) => host.host_id !== hostId),
    aliases: registry.aliases.filter((alias) => alias.host_id !== hostId),
    selections: registry.selections.filter((selection) => selection.host_id !== hostId),
  };
}

export function rememberSelection(
  registry: Registry,
  path: string,
  hostId: string,
  workspaceId: string,
): void {
  const key = normalizePathKey(path);
  registry.selections = registry.selections.filter((selection) => selection.path !== key);
  registry.selections.push({ path: key, host_id: hostId, workspace_id: workspaceId });
}

export function normalizePathKey(path: string): string {
  return path.replace(/\/+$/, "") || "/";
}

/** 最後に使った Host。一覧の並びと既定選択に使う。 */
export function mostRecentHost(registry: Registry): SavedHost | undefined {
  return [...registry.hosts].sort((left, right) => right.updated_at - left.updated_at)[0];
}

/** 登録済み Host の Workspace をすべて平坦に並べる。 */
export function allCandidates(
  registry: Registry,
): { host: SavedHost; workspace: WorkspaceChoice }[] {
  return registry.hosts.flatMap((host) =>
    host.workspaces.map((workspace) => ({ host, workspace })),
  );
}

export type ResolvedPath =
  | { kind: "resolved"; candidate: { host: SavedHost; workspace: WorkspaceChoice } }
  | { kind: "ambiguous"; candidates: { host: SavedHost; workspace: WorkspaceChoice }[] }
  | { kind: "unresolved"; candidates: { host: SavedHost; workspace: WorkspaceChoice }[] };

/** URL のセグメントから保存済みの接続を引く。 */
export function resolveSavedPath(
  segments: string[],
  registry: Registry,
  path: string,
): ResolvedPath {
  const key = normalizePathKey(path);
  const selection = registry.selections.find((entry) => entry.path === key);
  if (selection !== undefined) {
    const host = findHostById(registry, selection.host_id);
    const workspace = host?.workspaces.find(
      (candidate) => candidate.id === selection.workspace_id,
    );
    if (host !== undefined && workspace !== undefined) {
      return { kind: "resolved", candidate: { host, workspace } };
    }
  }
  const hostLabel = normalizeLabel(segments[0] ?? "");
  const workspaceLabel = normalizeLabel(segments[1] ?? "");
  const candidates = allCandidates(registry).filter((candidate) => {
    const hostMatch =
      normalizeLabel(candidate.host.host_name) === hostLabel ||
      registry.aliases.some(
        (alias) =>
          alias.kind === "host" &&
          alias.host_id === candidate.host.host_id &&
          normalizeLabel(alias.label) === hostLabel,
      );
    const workspaceMatch =
      normalizeLabel(candidate.workspace.name) === workspaceLabel ||
      registry.aliases.some(
        (alias) =>
          alias.kind === "workspace" &&
          alias.host_id === candidate.host.host_id &&
          alias.workspace_id === candidate.workspace.id &&
          normalizeLabel(alias.label) === workspaceLabel,
      );
    return hostMatch && workspaceMatch;
  });
  const unique = new Map<string, { host: SavedHost; workspace: WorkspaceChoice }>();
  for (const candidate of candidates) {
    unique.set(`${candidate.host.host_id}\n${candidate.workspace.id}`, candidate);
  }
  const values = [...unique.values()];
  if (values.length === 1) {
    return { kind: "resolved", candidate: values[0] };
  }
  if (values.length > 1) {
    return { kind: "ambiguous", candidates: values };
  }
  return { kind: "unresolved", candidates: allCandidates(registry) };
}

export type LegacyHost = {
  url: string;
  host_name: string;
  host_id?: string | null;
  workspaces: WorkspaceChoice[];
  updated_at: number;
};

export type LegacyAlias = {
  kind: "host" | "workspace";
  host_url: string;
  workspace_id?: string;
  label: string;
  created_at: number;
};

export type LegacySelection = { path: string; host_url: string; workspace_id: string };

export type LegacyRegistry = {
  hosts: LegacyHost[];
  aliases: LegacyAlias[];
  selections: LegacySelection[];
};

/** 旧 registry の alias。移行では形の崩れた要素を除外する。 */
export function isLegacyAlias(value: unknown): value is LegacyAlias {
  return (
    isRecord(value) &&
    (value.kind === "host" || value.kind === "workspace") &&
    typeof value.host_url === "string" &&
    typeof value.label === "string" &&
    typeof value.created_at === "number" &&
    (value.workspace_id === undefined || typeof value.workspace_id === "string")
  );
}

/** 旧 registry の path 選択。移行では形の崩れた要素を除外する。 */
export function isLegacySelection(value: unknown): value is LegacySelection {
  return (
    isRecord(value) &&
    typeof value.path === "string" &&
    typeof value.host_url === "string" &&
    typeof value.workspace_id === "string"
  );
}

/**
 * URL 単位で保存していた旧 registry を `host_id` 単位へ移す。
 *
 * `host_id` を持たない古い項目は URL を仮の識別子にする。次回の接続で実際の
 * `host_id` を書き戻すため、同じ Host が二重に並ぶことはない。
 */
export function migrateRegistry(
  legacy: LegacyRegistry,
  lookup: (
    url: string,
  ) => { endpoint: HostEndpoint; credential: string | null; client_id: string } | null,
): Registry {
  const registry = emptyRegistry();
  const hostIdForUrl = new Map<string, string>();
  for (const host of legacy.hosts) {
    const stored = lookup(host.url);
    if (stored === null) {
      continue;
    }
    const hostId = host.host_id !== null && host.host_id !== undefined && host.host_id !== ""
      ? host.host_id
      : host.url;
    hostIdForUrl.set(host.url, hostId);
    upsertHost(
      registry,
      {
        host_id: hostId,
        host_name: host.host_name,
        address: host.url,
        endpoint: stored.endpoint,
        credential: stored.credential,
        client_id: stored.client_id,
        workspaces: host.workspaces,
      },
      host.updated_at,
    );
  }
  for (const alias of legacy.aliases) {
    const hostId = hostIdForUrl.get(alias.host_url);
    if (hostId === undefined) {
      continue;
    }
    registry.aliases.push({
      kind: alias.kind,
      host_id: hostId,
      workspace_id: alias.workspace_id,
      label: alias.label,
      created_at: alias.created_at,
    });
  }
  pruneAliases(registry, Date.now());
  for (const selection of legacy.selections) {
    const hostId = hostIdForUrl.get(selection.host_url);
    if (hostId === undefined) {
      continue;
    }
    rememberSelection(registry, selection.path, hostId, selection.workspace_id);
  }
  return registry;
}
