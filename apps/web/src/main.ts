import init, { connectionInfo, is_ready, start } from "./generated/wasm/snowfairy_ui.js";
import {
  adoptHostId,
  allCandidates,
  displayHostName,
  findHostById,
  isLegacyAlias,
  isLegacySelection,
  mostRecentHost,
  normalizePathKey,
  parseRegistry,
  rememberSelection,
  removeHost,
  resolveSavedPath,
  serializeRegistry,
  upsertHost,
  type HostEndpoint,
  type LegacyRegistry,
  type Registry,
  type SavedHost,
  type WorkspaceChoice,
  migrateRegistry,
} from "./hosts.js";
import {
  mountHostSwitcher,
  showHostSwitcherError,
  unmountHostSwitcher,
  type HostSwitcherAction,
} from "./host-switcher.js";
import {
  hostIdentity,
  parseInviteFragment,
  selectClientId,
  type InviteFragment,
} from "./invite.js";

const APP_NAME = "Snowfairy Web";

const root = document.querySelector<HTMLElement>("#app");
if (root === null) {
  throw new Error(`${APP_NAME} root was not found`);
}

root.innerHTML = `<section class="loading" role="status"><strong>${APP_NAME}</strong><span>Desktop UI を読み込んでいます…</span></section>`;

const STORAGE = {
  registry: "snowfairy.registry.v2",
  // 旧形式。`host_id` 単位の registry へ移したら読まない。
  legacyClientId: "snowfairy.clientId",
  legacyRegistry: "snowfairy.registry.v1",
  legacyUrl: "snowfairy.url",
  legacyWorkspace: "snowfairy.workspace",
  // Host URL ごとの WebSocket 接続先。旧形式の移行にだけ読む。
  legacyEndpoint: "snowfairy.endpoint.",
};
const LEGACY_WARNING =
  "旧形式の URL に含まれる接続先・token は使用しません。接続先を選ぶか、保存済みの接続から開き直してください。";

type ConnectionInfo = {
  host_name: string;
  host_id?: string | null;
  workspace_name: string;
  workspace_id: string;
  can_switch: boolean;
  workspaces: Array<{ id: string; name: string }>;
};

type Candidate = { host: SavedHost; workspace: WorkspaceChoice };

type FragmentState = { invite?: InviteFragment };

type Target = {
  address: string;
  endpoint: HostEndpoint;
  /** 保存済み接続から開く場合の `host_id`。招待からは未確定なので null。 */
  hostId: string | null;
};

let connectedUrl: string | null = null;
let connectedHostId: string | null = null;

function createClientId(): string {
  if (typeof crypto.randomUUID === "function") {
    return crypto.randomUUID();
  }
  const bytes = new Uint8Array(16);
  crypto.getRandomValues(bytes);
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
  return [hex.slice(0, 8), hex.slice(8, 12), hex.slice(12, 16), hex.slice(16, 20), hex.slice(20)].join(
    "-",
  );
}

function escapeHtml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

function readLocal(key: string): string | null {
  try {
    return localStorage.getItem(key);
  } catch {
    return null;
  }
}

function writeLocal(key: string, value: string): boolean {
  try {
    localStorage.setItem(key, value);
    return true;
  } catch {
    // 保存領域へアクセスできない場合は、その場の接続だけを続ける。
    return false;
  }
}

function removeLocalItem(key: string) {
  try {
    localStorage.removeItem(key);
  } catch {
    // 保存領域へアクセスできない場合は何もしない。
  }
}

function readSession(key: string): string | null {
  try {
    return sessionStorage.getItem(key);
  } catch {
    return null;
  }
}

function removeSession(key: string) {
  try {
    sessionStorage.removeItem(key);
  } catch {
    // 保存領域へアクセスできない場合は何もしない。
  }
}

function isEndpoint(value: unknown): value is HostEndpoint {
  if (typeof value !== "object" || value === null) {
    return false;
  }
  const record = value as Record<string, unknown>;
  return typeof record.host === "string";
}

function readLegacyEndpoint(hostUrl: string): HostEndpoint | null {
  const raw = readLocal(`${STORAGE.legacyEndpoint}${hostUrl}`);
  if (raw === null) {
    return null;
  }
  try {
    const value = JSON.parse(raw) as unknown;
    return isEndpoint(value) ? value : null;
  } catch {
    return null;
  }
}

/** URL 単位で保存していた旧 registry を読む。形が崩れた項目は捨てる。 */
function loadLegacyRegistry(): LegacyRegistry | null {
  const raw = readLocal(STORAGE.legacyRegistry);
  if (raw === null) {
    return null;
  }
  try {
    const value = JSON.parse(raw) as Partial<LegacyRegistry>;
    return {
      hosts: Array.isArray(value.hosts)
        ? value.hosts.filter(
            (host) =>
              typeof host?.url === "string" &&
              typeof host?.host_name === "string" &&
              Array.isArray(host?.workspaces),
          )
        : [],
      aliases: Array.isArray(value.aliases) ? value.aliases.filter(isLegacyAlias) : [],
      selections: Array.isArray(value.selections)
        ? value.selections.filter(isLegacySelection)
        : [],
    };
  } catch {
    return null;
  }
}

function loadRegistry(): Registry {
  const stored = readLocal(STORAGE.registry);
  if (stored !== null) {
    return parseRegistry(stored);
  }
  const legacy = loadLegacyRegistry();
  if (legacy === null) {
    return parseRegistry(null);
  }
  // 端末 ID は Host ごとに持つ。旧形式は 1 つの Host だけを保存していた。
  const legacyClientId = readLocal(STORAGE.legacyClientId) ?? createClientId();
  const registry = migrateRegistry(legacy, (url) => {
    const endpoint = readLegacyEndpoint(url);
    if (endpoint === null) {
      return null;
    }
    return { endpoint, credential: readLocal(url), client_id: legacyClientId };
  });
  // 保存に失敗した場合、旧形式は残して次回もう一度移行する。
  if (!saveRegistry(registry)) {
    return registry;
  }
  removeLocalItem(STORAGE.legacyClientId);
  removeLocalItem(STORAGE.legacyRegistry);
  removeLocalItem(STORAGE.legacyUrl);
  removeLocalItem(STORAGE.legacyWorkspace);
  for (const host of legacy.hosts) {
    removeLocalItem(host.url);
    removeLocalItem(`${STORAGE.legacyEndpoint}${host.url}`);
  }
  return registry;
}

function saveRegistry(registry: Registry): boolean {
  return writeLocal(STORAGE.registry, serializeRegistry(registry));
}

function decodePathSegment(part: string): string {
  let value: string;
  try {
    value = decodeURIComponent(part);
  } catch {
    return part;
  }
  if (!value.startsWith("~")) {
    return value;
  }
  const hex = value.slice(1);
  if (hex === "") {
    return "";
  }
  if (hex.length % 2 !== 0 || !/^[0-9a-f]+$/i.test(hex)) {
    return value;
  }
  const pairs = hex.match(/../g);
  if (pairs === null) {
    return value;
  }
  try {
    return new TextDecoder().decode(
      new Uint8Array(pairs.map((pair) => Number.parseInt(pair, 16))),
    );
  } catch {
    return value;
  }
}

function encodePathSegment(segment: string): string {
  const value = segment.trim();
  // 空・dot-only・`~` 始まりは、URL の正規化で別のパスにならないよう hex 退避する。
  if (value !== "" && value !== "." && value !== ".." && !value.startsWith("~")) {
    return encodeURIComponent(value);
  }
  const bytes = new TextEncoder().encode(value);
  const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
  return `~${hex}`;
}

function splitPath(): string[] {
  const parts = location.pathname.split("/").filter((part) => part !== "");
  return parts.map(decodePathSegment);
}

function pathFromSegments(segments: string[]): string {
  return `/${segments.map(encodePathSegment).join("/")}`;
}

function pathFromCandidate(candidate: Candidate): string {
  return pathFromSegments([displayHostName(candidate.host), candidate.workspace.name]);
}

function workspaceChoices(info: ConnectionInfo): WorkspaceChoice[] {
  const choices = [...info.workspaces];
  if (!choices.some((workspace) => workspace.id === info.workspace_id)) {
    choices.push({ id: info.workspace_id, name: info.workspace_name });
  }
  const unique = new Map<string, WorkspaceChoice>();
  for (const choice of choices) {
    if (!unique.has(choice.id)) {
      unique.set(choice.id, { id: choice.id, name: choice.name });
    }
  }
  return [...unique.values()];
}

function shortWorkspaceLabel(info: ConnectionInfo): string {
  const name = info.workspace_name.trim().replace(/\s+/g, " ");
  if (name === "" || name === info.workspace_id) {
    return "Workspace";
  }
  return name;
}

function windowTitle(info: ConnectionInfo): string {
  return `${shortWorkspaceLabel(info)} - ${APP_NAME}`;
}

function readFragment(): FragmentState | null {
  const invite = parseInviteFragment(location.hash);
  if (invite !== null) return { invite };
  return null;
}

function clearFragment() {
  history.replaceState(null, "", location.pathname + location.search);
}

function stripLegacyQuery(): boolean {
  const params = new URLSearchParams(location.search);
  const legacy = params.has("url") || params.has("workspace") || params.has("token");
  if (!legacy) {
    return false;
  }
  params.delete("url");
  params.delete("workspace");
  params.delete("token");
  const search = params.toString();
  history.replaceState(
    null,
    "",
    location.pathname + (search === "" ? "" : `?${search}`) + location.hash,
  );
  return true;
}

function fail(error: unknown) {
  root!.hidden = false;
  root!.classList.add("error");
  root!.textContent = `起動できません: ${String(error)}。WebGPU/WebGL2 が有効なブラウザーで開いてください。`;
  document.body.dataset.snowfairy = "error";
}

function showLoginError(error: unknown) {
  const element = document.querySelector<HTMLElement>("#login-error");
  if (element === null) {
    return;
  }
  element.hidden = false;
  element.textContent = `接続できません: ${String(error)}`;
}

function setLoginBusy(busy: boolean) {
  const form = document.querySelector<HTMLFormElement>("#login");
  if (form === null) {
    return;
  }
  for (const element of form.elements) {
    if (element instanceof HTMLInputElement || element instanceof HTMLButtonElement) {
      element.disabled = busy;
    }
  }
  const button = form.querySelector<HTMLButtonElement>("button[type=submit]");
  if (button !== null) {
    button.textContent = busy ? "接続中…" : "接続";
  }
}

function readConnectionInfo(): ConnectionInfo | null {
  const raw = connectionInfo();
  if (raw === undefined || raw === null) {
    return null;
  }
  try {
    return JSON.parse(raw) as ConnectionInfo;
  } catch {
    return null;
  }
}

/**
 * Host へ接続して UI を起動する。
 *
 * 認証情報は `host_id` 単位で保存しているため、招待からの初回接続だけが
 * 空の状態から始まる。
 */
async function launch(
  backend: string,
  target: Target,
  workspace: string,
  token: string | null,
  idToken: string | null,
) {
  // 新しい招待は端末の再登録でも使う。失敗時に既存 credential の ID を壊さない。
  const saved = target.hostId === null ? undefined : findHostById(loadRegistry(), target.hostId);
  const clientId = selectClientId(token, saved?.client_id ?? null, createClientId);
  const credential = token === null && saved !== undefined ? saved.credential : null;

  await init();
  const fresh = await start(
    backend,
    target.address,
    workspace,
    token,
    credential,
    idToken,
    clientId,
    target.endpoint.host,
  );
  if (token !== null && (fresh === undefined || fresh === null || fresh === "")) {
    throw new Error("招待から credential を保存できませんでした");
  }
  if (token !== null) clearOidcToken(target.address);

  // 端末トークンは pairing の応答でしか得られないため、描画の完了を待たずに保存する。
  connectedUrl = target.address;
  const info = readConnectionInfo();
  if (info !== null) {
    applyConnectedInfo(target, info, fresh ?? null, clientId);
  }

  const deadline = performance.now() + 20_000;
  while (!is_ready()) {
    if (document.body.dataset.snowfairy === "error") {
      return;
    }
    if (performance.now() > deadline) {
      throw new Error("描画の初期化がtimeoutしました");
    }
    await new Promise(requestAnimationFrame);
  }
  root!.hidden = true;
  document.body.dataset.snowfairy = "ready";
  // Host 表示は ready 後にだけ置く。接続直後の applyConnectedInfo ではまだ外れている。
  refreshHostSwitcher();
}

/**
 * 接続結果を `host_id` 単位で保存し、URL と Host 表示を追従させる。
 *
 * 同じ `host_id` へ別のアドレスで接続した場合は、この 1 件を更新する。
 */
function applyConnectedInfo(
  target: Target,
  info: ConnectionInfo,
  credential: string | null,
  clientId: string,
) {
  const registry = loadRegistry();
  const hostId = info.host_id ?? target.hostId ?? target.address;
  adoptHostId(registry, target.hostId, hostId);
  // 新しい credential を発行していない接続では、保存済みの credential に紐付く
  // 端末 ID を書き換えない。別タブの再登録で credential と ID の組がずれるため。
  const saved = findHostById(registry, hostId);
  const storedClientId = credential === null && saved !== undefined ? saved.client_id : clientId;
  upsertHost(
    registry,
    {
      host_id: hostId,
      host_name: info.host_name,
      address: target.address,
      endpoint: target.endpoint,
      credential,
      client_id: storedClientId,
      workspaces: workspaceChoices(info),
    },
    Date.now(),
  );
  const path = pathFromSegments([info.host_name, info.workspace_name]);
  rememberSelection(registry, path, hostId, info.workspace_id);
  saveRegistry(registry);
  connectedHostId = hostId;
  history.replaceState(null, "", `${path}${location.search}`);
  document.title = windowTitle(info);
  refreshHostSwitcher();
}

// アプリ内で Workspace を切り替えたとき、ページを遷移せず URL と保存済み選択を追従させる。
function applySwitchedInfo(info: ConnectionInfo) {
  if (connectedUrl === null || connectedHostId === null) {
    return;
  }
  const registry = loadRegistry();
  const saved = findHostById(registry, connectedHostId);
  if (saved === undefined) {
    return;
  }
  upsertHost(
    registry,
    {
      host_id: saved.host_id,
      host_name: info.host_name,
      address: saved.address,
      endpoint: saved.endpoint,
      credential: null,
      client_id: saved.client_id,
      workspaces: workspaceChoices(info),
    },
    Date.now(),
  );
  const path = pathFromSegments([info.host_name, info.workspace_name]);
  rememberSelection(registry, path, saved.host_id, info.workspace_id);
  saveRegistry(registry);
  history.replaceState(null, "", `${path}${location.search}${location.hash}`);
  document.title = windowTitle(info);
  refreshHostSwitcher();
}

async function connect(
  backend: string,
  target: Target,
  workspace: string,
  token: string,
) {
  const idToken = token === "" ? readOidcToken(target.address) : null;
  try {
    await launch(backend, target, workspace, token === "" ? null : token, idToken);
  } catch (error) {
    if (idToken === null) {
      throw error;
    }
    clearOidcToken(target.address);
    if (token === "" && (target.hostId === null || !hasCredential(target.hostId))) {
      throw error;
    }
    await launch(backend, target, workspace, token === "" ? null : token, null);
  }
}

async function launchDemo(backend: string) {
  await init();
  await start(backend, null, null, null, null, null, createClientId(), null);
  const deadline = performance.now() + 20_000;
  while (!is_ready()) {
    if (document.body.dataset.snowfairy === "error") {
      return;
    }
    if (performance.now() > deadline) {
      throw new Error("描画の初期化がtimeoutしました");
    }
    await new Promise(requestAnimationFrame);
  }
  root!.hidden = true;
  document.body.dataset.snowfairy = "ready";
  document.title = APP_NAME;
}

function bridgeOrigin(hostUrl: string): string | null {
  try {
    const url = new URL(hostUrl);
    if (url.protocol === "ws:") {
      url.protocol = "http:";
    } else if (url.protocol === "wss:") {
      url.protocol = "https:";
    } else if (url.protocol !== "http:" && url.protocol !== "https:") {
      return null;
    }
    return url.origin;
  } catch {
    return null;
  }
}

function oidcStorageKey(hostUrl: string): string | null {
  const origin = bridgeOrigin(hostUrl);
  return origin === null ? null : `snowfairy.oidc.${origin}`;
}

function readOidcToken(hostUrl: string): string | null {
  const key = oidcStorageKey(hostUrl);
  if (key === null) {
    return null;
  }
  return readSession(key);
}

function writeOidcToken(hostUrl: string, token: string): boolean {
  const key = oidcStorageKey(hostUrl);
  if (key === null) {
    return false;
  }
  try {
    sessionStorage.setItem(key, token);
    return true;
  } catch {
    return false;
  }
}

function clearOidcToken(hostUrl: string) {
  const key = oidcStorageKey(hostUrl);
  if (key === null) {
    return;
  }
  removeSession(key);
}

function hasCredential(hostId: string): boolean {
  const host = findHostById(loadRegistry(), hostId);
  return host?.credential !== null && host?.credential !== undefined;
}

function defaultLoginUrl(registry: Registry): string {
  return mostRecentHost(registry)?.address ?? hostIdentity(location.href);
}

function defaultLoginWorkspace(registry: Registry): string {
  return mostRecentHost(registry)?.workspaces[0]?.id ?? "";
}

function noticeHtml(notice: string | null): string {
  return notice === null ? "" : `<p class="login-notice">${escapeHtml(notice)}</p>`;
}

function showLogin(
  defaultUrl: string,
  defaultWorkspace: string,
  notice: string | null,
  error?: unknown,
  /** 保存済み接続から来た場合の Host。同じページ URL に複数の Host があるため。 */
  hostId?: string,
) {
  root!.classList.remove("error");
  root!.hidden = false;
  root!.innerHTML = `
    <form class="login" id="login">
      <h1>${APP_NAME}</h1>
      <p class="login-lead">Desktop の設定で発行した招待リンクを開くか、ここに貼り付けてください。</p>
      ${noticeHtml(notice)}
      <label>
        <span>招待リンク</span>
        <input name="invite" type="url" required autocomplete="off" placeholder="http://.../#/connect?host=...&token=..." />
      </label>
      <button type="submit">接続</button>
      <button type="button" class="secondary" id="oidc-login">OIDC でログイン</button>
      <p class="login-error" id="login-error" hidden></p>
      <a class="login-demo" href="/">Workspace 一覧に戻る</a>
    </form>
  `;

  const form = document.querySelector<HTMLFormElement>("#login");
  if (form === null) {
    return;
  }
  if (error !== undefined) {
    showLoginError(error);
  }

  const backend = () => new URLSearchParams(location.search).get("backend") ?? "auto";

  form.addEventListener("submit", (event) => {
    event.preventDefault();
    const value = String(new FormData(form).get("invite") ?? "").trim();
    let invitation: URL;
    try {
      invitation = new URL(value);
    } catch {
      showLoginError("招待リンクを入力してください");
      return;
    }
    if (!["http:", "https:"].includes(invitation.protocol) || !parseInviteFragment(invitation.hash)?.valid) {
      showLoginError("招待リンクの形式が正しくありません");
      return;
    }
    // 同じ接続元への招待は fragment だけの遷移になり再読み込みされないため、
    // URL を差し替えたうえで同じ文書のまま接続処理を実行する。
    if (
      invitation.origin === location.origin &&
      invitation.pathname === location.pathname &&
      invitation.search === location.search &&
      invitation.hash.startsWith("#/connect")
    ) {
      history.replaceState(null, "", `${location.pathname}${location.search}${invitation.hash}`);
      void handleInviteFragment(backend());
      return;
    }
    location.assign(invitation.href);
  });

  form.querySelector<HTMLButtonElement>("#oidc-login")?.addEventListener("click", () => {
    const registry = loadRegistry();
    // 再ログインは表示中の接続先に対して行う。未指定の場合だけ最近の Host を使う。
    const url = defaultUrl === "" ? defaultLoginUrl(registry) : defaultUrl;
    // boot() が保存済みパスから渡した Workspace を再ログインでも維持する。
    const workspace = defaultWorkspace;
    const token = "";
    const origin = bridgeOrigin(url);
    if (origin === null) {
      showLoginError("Host URL が不正です");
      return;
    }
    // 同じページ URL に複数の Host があるため、指定があればその Host を使う。
    const saved =
      hostId === undefined
        ? registry.hosts.find((host) => host.address === url)
        : findHostById(registry, hostId);
    if (saved === undefined) {
      showLoginError("保存済みの Host がありません。招待リンクを開いてください");
      return;
    }
    const popup = window.open(
      `${origin}/auth/oidc/start`,
      "snowfairy-oidc",
      "popup,width=520,height=680",
    );
    if (popup === null) {
      showLoginError("ポップアップがブロックされました。ブラウザーの設定を確認してください");
      return;
    }
    setLoginBusy(true);
    const target = { address: url, endpoint: saved.endpoint, hostId: saved.host_id };

    let settled = false;
    let closedTimer = 0;
    const onMessage = (event: MessageEvent) => {
      if (event.origin !== origin || event.source !== popup) {
        return;
      }
      const data = event.data as { type?: unknown; idToken?: unknown } | null;
      if (
        data === null ||
        typeof data !== "object" ||
        data.type !== "snowfairy.oidc" ||
        typeof data.idToken !== "string" ||
        data.idToken === ""
      ) {
        return;
      }
      settled = true;
      cleanup();
      if (!writeOidcToken(url, data.idToken)) {
        setLoginBusy(false);
        showLoginError("ID Token を保存できません。ブラウザーの保存領域を確認してください");
        try {
          popup?.close();
        } catch {
          // 既に閉じている場合は何もしない。
        }
        return;
      }
      void connect(backend(), target, workspace, token).catch((connectError) => {
        setLoginBusy(false);
        showLoginError(connectError);
      });
    };
    const cleanup = () => {
      window.removeEventListener("message", onMessage);
      window.clearInterval(closedTimer);
    };
    closedTimer = window.setInterval(() => {
      if (popup.closed && !settled) {
        settled = true;
        cleanup();
        setLoginBusy(false);
        showLoginError("ログインがキャンセルされました");
      }
    }, 500);
    window.addEventListener("message", onMessage);
  });
}

function candidateMarkup(candidate: Candidate, index: number): string {
  const path = pathFromCandidate(candidate);
  const hostName = displayHostName(candidate.host);
  const workspaceName = candidate.workspace.name.trim() || "Workspace";
  return `
    <li>
      <a href="${escapeHtml(path)}" class="workspace-link"
        data-host-id="${escapeHtml(candidate.host.host_id)}"
        data-workspace="${escapeHtml(candidate.workspace.id)}"
        data-index="${index}">
        <span>${escapeHtml(workspaceName)}</span>
        <small>${escapeHtml(hostName)}</small>
      </a>
    </li>
  `;
}

function targetForHost(host: SavedHost): Target {
  return { address: host.address, endpoint: host.endpoint, hostId: host.host_id };
}

function attachCandidateLinks(notice: string | null) {
  const backend = new URLSearchParams(location.search).get("backend") ?? "auto";
  for (const link of root!.querySelectorAll<HTMLAnchorElement>(".workspace-link")) {
    link.addEventListener("click", (event) => {
      if (
        event.defaultPrevented ||
        event.button !== 0 ||
        event.metaKey ||
        event.ctrlKey ||
        event.shiftKey ||
        event.altKey
      ) {
        return;
      }
      const hostId = link.dataset.hostId;
      const workspace = link.dataset.workspace;
      const host = hostId === undefined ? undefined : findHostById(loadRegistry(), hostId);
      if (host === undefined || workspace === undefined) {
        return;
      }
      event.preventDefault();
      void connect(backend, targetForHost(host), workspace, "").catch((error) => {
        showLogin(host.address, workspace, notice, error, host.host_id);
      });
    });
  }
}

function showWorkspaceList(registry: Registry, notice: string | null) {
  const candidates = allCandidates(registry);
  if (candidates.length === 0) {
    showLogin(defaultLoginUrl(registry), defaultLoginWorkspace(registry), notice);
    return;
  }
  root!.classList.remove("error");
  root!.hidden = false;
  root!.innerHTML = `
    <section class="workspace-list">
      <h1>${APP_NAME}</h1>
      <p class="login-lead">開く Workspace を選びます。</p>
      ${noticeHtml(notice)}
      <ul class="workspace-groups">
        ${registry.hosts
          .map(
            (host) => `
          <li class="workspace-group">
            <strong>${escapeHtml(displayHostName(host))}</strong>
            <ul>
              ${host.workspaces.map((workspace, index) => candidateMarkup({ host, workspace }, index)).join("")}
            </ul>
            <button type="button" class="secondary forget-host" data-host-id="${escapeHtml(host.host_id)}">このブラウザーから接続情報を削除</button>
          </li>
        `,
          )
          .join("")}
      </ul>
      <button type="button" class="secondary" id="show-login">別の Host に接続…</button>
    </section>
  `;
  attachCandidateLinks(notice);
  for (const button of root!.querySelectorAll<HTMLButtonElement>(".forget-host")) {
    button.addEventListener("click", () => {
      const hostId = button.dataset.hostId;
      if (hostId === undefined) return;
      const current = loadRegistry();
      const removed = findHostById(current, hostId);
      const updated = removeHost(current, hostId);
      // 保存に失敗したら消えていない。削除済みとして一覧を作り直さない。
      if (!saveRegistry(updated)) {
        showWorkspaceList(current, "接続情報を削除できませんでした。ブラウザーの保存領域を確認してください。");
        return;
      }
      const removedKey = removed === undefined ? null : oidcStorageKey(removed.address);
      if (removedKey !== null) {
        removeSession(removedKey);
      }
      showWorkspaceList(updated, "このブラウザーの接続情報を削除しました。Host の端末失効は Desktop で行えます。");
    });
  }
  root!.querySelector<HTMLButtonElement>("#show-login")?.addEventListener("click", () => {
    showLogin(defaultLoginUrl(registry), defaultLoginWorkspace(registry), notice);
  });
}

function showPicker(
  hostLabel: string,
  workspaceLabel: string,
  candidates: Candidate[],
  notice: string | null,
) {
  const reason =
    notice ??
    `「${hostLabel} / ${workspaceLabel}」は一意に解決できません。開く Workspace を選んでください。`;
  root!.classList.remove("error");
  root!.hidden = false;
  root!.innerHTML = `
    <section class="workspace-list">
      <h1>Workspace を選択</h1>
      ${noticeHtml(reason)}
      <ul class="workspace-groups">
        ${candidates
          .map((candidate, index) => candidateMarkup(candidate, index))
          .join("")}
      </ul>
      <a class="login-demo" href="/">Workspace 一覧に戻る</a>
    </section>
  `;
  attachCandidateLinks(reason);
}

/** fragment の招待を処理する。同じ文書からの再実行でも冪等に動く。 */
async function handleInviteFragment(backend: string): Promise<void> {
  const invite = parseInviteFragment(location.hash);
  if (invite === null) {
    return;
  }
  clearFragment();
  const address = hostIdentity(location.href);
  if (!invite.valid) {
    showLogin(address, "", "招待リンクの形式が正しくありません。Desktop から新しい招待を発行してください。");
    return;
  }
  const endpoint: HostEndpoint = { host: invite.host };
  try {
    await connect(backend, { address, endpoint, hostId: null }, "", invite.token);
  } catch (error) {
    showLogin(address, "", "招待リンクで接続できませんでした。token は URL から削除済みです。", error);
  }
}

/**
 * 新規接続はページを開き直す。
 *
 * GPUI の接続はページの寿命と一体なので、接続先の異なる Host へは
 * 文書を読み直して `#/connect` からやり直す。
 */
function openConnectFragment(fragment: string): void {
  const url = new URL("/", location.origin);
  url.search = location.search;
  url.hash = fragment;
  location.assign(url.href);
}

/** 手入力から招待 fragment を組み立てる。検証は fragment の parser に任せる。 */
function manualFragment(host: string, token: string): string | null {
  const fragment = `#/connect?host=${encodeURIComponent(host)}&token=${encodeURIComponent(token)}`;
  return parseInviteFragment(fragment)?.valid === true ? fragment : null;
}

function refreshHostSwitcher() {
  if (document.body.dataset.snowfairy !== "ready") {
    unmountHostSwitcher();
    return;
  }
  const registry = loadRegistry();
  mountHostSwitcher({
    hosts: [...registry.hosts].sort((left, right) => right.updated_at - left.updated_at),
    currentHostId: connectedHostId,
    onAction: handleHostSwitcherAction,
  });
}

function handleHostSwitcherAction(action: HostSwitcherAction) {
  switch (action.kind) {
    case "switch": {
      const registry = loadRegistry();
      const host = findHostById(registry, action.hostId);
      const workspace = host?.workspaces[0];
      if (host === undefined || workspace === undefined) {
        showHostSwitcherError("この Host には開ける Workspace がありません");
        return;
      }
      if (host.host_id === connectedHostId) {
        return;
      }
      // 表示名が同じ Host があっても、遷移先の解決が別 Host を選ばないよう先に記録する。
      const path = pathFromSegments([displayHostName(host), workspace.name]);
      rememberSelection(registry, path, host.host_id, workspace.id);
      // 保存できていない選択で開き直すと別の Host に繋ぐため、成功した時だけ遷移する。
      if (!saveRegistry(registry)) {
        showHostSwitcherError("切替先の保存に失敗しました。ブラウザーの保存領域を確認してください");
        return;
      }
      location.assign(`${path}${location.search}`);
      return;
    }
    case "invite": {
      let invitation: URL;
      try {
        invitation = new URL(action.value);
      } catch {
        showHostSwitcherError("招待リンクを入力してください");
        return;
      }
      if (!["http:", "https:"].includes(invitation.protocol)) {
        showHostSwitcherError("招待リンクの形式が正しくありません");
        return;
      }
      if (parseInviteFragment(invitation.hash)?.valid !== true) {
        showHostSwitcherError("招待リンクの形式が正しくありません");
        return;
      }
      // 同一 origin・同一パスなら fragment だけの遷移になり、接続済みの GPUI が残る。
      // 別 origin は replaceState できないため、そのまま location.assign へ渡す。
      if (
        invitation.origin === location.origin &&
        invitation.pathname === location.pathname &&
        invitation.search === location.search
      ) {
        history.replaceState(null, "", invitation.href);
        location.reload();
        return;
      }
      location.assign(invitation.href);
      return;
    }
    case "manual": {
      const fragment = manualFragment(action.host, action.token);
      if (fragment === null) {
        showHostSwitcherError("接続先は host:port、招待トークンは 64 桁の hex で入力してください");
        return;
      }
      openConnectFragment(fragment);
      return;
    }
    case "forget": {
      const current = loadRegistry();
      const removed = findHostById(current, action.hostId);
      const registry = removeHost(current, action.hostId);
      if (!saveRegistry(registry)) {
        showHostSwitcherError("接続情報を削除できませんでした。ブラウザーの保存領域を確認してください");
        return;
      }
      const oidcKey = removed === undefined ? null : oidcStorageKey(removed.address);
      if (oidcKey !== null) {
        removeSession(oidcKey);
      }
      if (action.hostId === connectedHostId) {
        connectedHostId = null;
      }
      refreshHostSwitcher();
      return;
    }
  }
}

async function boot() {
  try {
    const legacy = stripLegacyQuery();
    const params = new URLSearchParams(location.search);
    const backend = params.get("backend") ?? "auto";
    const fragment = readFragment();
    const segments = splitPath();
    if (fragment?.invite !== undefined) {
      await handleInviteFragment(backend);
      return;
    }

    if (params.get("demo") === "1") {
      await launchDemo(backend);
      return;
    }
    const registry = loadRegistry();
    if (segments.length === 0) {
      showWorkspaceList(registry, legacy ? LEGACY_WARNING : null);
      return;
    }
    if (segments.length !== 2) {
      showWorkspaceList(
        registry,
        legacy ? LEGACY_WARNING : "URL の形式を解釈できません。Workspace を選び直してください。",
      );
      return;
    }
    // 選択は復号済みセグメントから作る。`/l%61b/project` と `/lab/project` を同じ扱いにする。
    const resolved = resolveSavedPath(
      segments,
      registry,
      normalizePathKey(pathFromSegments(segments)),
    );
    if (resolved.kind === "resolved") {
      const { host, workspace } = resolved.candidate;
      if (host.credential === null && readOidcToken(host.address) === null) {
        showLogin(host.address, workspace.id, legacy ? LEGACY_WARNING : null, undefined, host.host_id);
        return;
      }
      try {
        await connect(backend, targetForHost(host), workspace.id, "");
      } catch (error) {
        showLogin(host.address, workspace.id, legacy ? LEGACY_WARNING : null, error, host.host_id);
      }
      return;
    }
    if (resolved.kind === "ambiguous") {
      showPicker(
        segments[0] ?? "",
        segments[1] ?? "",
        resolved.candidates,
        legacy ? LEGACY_WARNING : null,
      );
      return;
    }
    if (resolved.candidates.length === 0) {
      showLogin(
        defaultLoginUrl(registry),
        defaultLoginWorkspace(registry),
        legacy ? LEGACY_WARNING : "この URL の Workspace は保存されていません。Host に接続してください。",
      );
      return;
    }
    showPicker(
      segments[0] ?? "",
      segments[1] ?? "",
      resolved.candidates,
      legacy ? LEGACY_WARNING : "この URL の Workspace は見つかりません。候補から選んでください。",
    );
  } catch (error) {
    fail(error);
  }
}

window.addEventListener("snowfairy:workspace-switched", (event) => {
  const detail = (event as CustomEvent<unknown>).detail;
  if (typeof detail !== "string") {
    return;
  }
  try {
    applySwitchedInfo(JSON.parse(detail) as ConnectionInfo);
  } catch {
    // 不正な通知では URL と保存済み選択を変更しない。
  }
});

window.addEventListener("error", (event) => fail(event.message));
window.addEventListener("unhandledrejection", (event) => fail(event.reason));
window.addEventListener("hashchange", () => {
  const backend = new URLSearchParams(location.search).get("backend") ?? "auto";
  void handleInviteFragment(backend);
});
void boot();
