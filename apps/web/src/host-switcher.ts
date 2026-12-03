/**
 * Web 専用の Host 表示・切替 UI。
 *
 * ヘッダー中央（Workspace 名とブランチ表示）とは独立して、右上の検索アイコンの
 * 左に置く。GPUI が描くヘッダーの上に重ねるため、位置は `style.css` の
 * `--host-switcher-*` で合わせる。
 */

import { displayHostName, type SavedHost } from "./hosts.js";

export type HostSwitcherAction =
  | { kind: "switch"; hostId: string }
  | { kind: "invite"; value: string }
  | { kind: "manual"; host: string; sha256: string; token: string }
  | { kind: "forget"; hostId: string };

export type HostSwitcherOptions = {
  hosts: SavedHost[];
  currentHostId: string | null;
  onAction: (action: HostSwitcherAction) => void;
};

const ROOT_ID = "host-switcher";

/** 表示を作り直すときに外す、直前の document リスナー。 */
let detachPrevious: (() => void) | null = null;

function escapeHtml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;")
    .replaceAll("'", "&#39;");
}

function currentLabel(options: HostSwitcherOptions): string {
  const current = options.hosts.find((host) => host.host_id === options.currentHostId);
  return current === undefined ? "Host" : displayHostName(current);
}

function hostRows(options: HostSwitcherOptions): string {
  if (options.hosts.length === 0) {
    return `<li class="host-switcher-empty">接続済みの Host はありません</li>`;
  }
  return options.hosts
    .map((host) => {
      const current = host.host_id === options.currentHostId;
      return `
        <li class="host-switcher-item">
          <button type="button" class="host-switcher-select"
            data-testid="host-switcher-host"
            data-host-id="${escapeHtml(host.host_id)}"
            data-current="${current}"
            ${current ? 'aria-current="true"' : ""}>
            <span class="host-switcher-name">${escapeHtml(displayHostName(host))}</span>
            <small>${escapeHtml(host.endpoint.host)}</small>
          </button>
          <button type="button" class="host-switcher-forget"
            data-testid="host-switcher-forget"
            data-host-id="${escapeHtml(host.host_id)}"
            title="このブラウザーから接続情報を削除">削除</button>
        </li>
      `;
    })
    .join("");
}

function panelMarkup(options: HostSwitcherOptions): string {
  return `
    <div class="host-switcher-panel" id="host-switcher-panel" data-testid="host-switcher-panel" hidden>
      <section>
        <h2>接続済みの Host</h2>
        <ul class="host-switcher-list">${hostRows(options)}</ul>
      </section>
      <section>
        <h2>新規接続</h2>
        <form class="host-switcher-invite" id="host-switcher-invite">
          <label>
            <span>招待リンク</span>
            <input name="invite" type="text" autocomplete="off"
              placeholder="http://.../#/connect?host=...&name=...&sha256=...&token=..." />
          </label>
          <button type="submit" data-testid="host-switcher-invite-submit">招待で接続</button>
        </form>
        <form class="host-switcher-manual" id="host-switcher-manual">
          <label>
            <span>接続先（IP またはドメイン:ポート）</span>
            <input name="host" type="text" autocomplete="off" placeholder="100.64.1.23:4787" />
          </label>
          <label>
            <span>証明書 SHA-256</span>
            <input name="sha256" type="text" autocomplete="off" placeholder="64 桁の hex" />
          </label>
          <label>
            <span>招待トークン</span>
            <input name="token" type="text" autocomplete="off" placeholder="64 桁の hex" />
          </label>
          <button type="submit" data-testid="host-switcher-manual-submit">接続</button>
        </form>
        <p class="host-switcher-error" id="host-switcher-error" data-testid="host-switcher-error" hidden></p>
      </section>
    </div>
  `;
}

/** 表示を作り直す。既にある要素は置き換える。 */
export function mountHostSwitcher(options: HostSwitcherOptions): void {
  unmountHostSwitcher();
  const root = document.createElement("div");
  root.id = ROOT_ID;
  root.dataset.testid = "host-switcher";
  root.innerHTML = `
    <button type="button" class="host-switcher-trigger"
      data-testid="host-switcher-trigger"
      aria-haspopup="true" aria-expanded="false"
      aria-controls="host-switcher-panel">
      <span class="host-switcher-label">${escapeHtml(currentLabel(options))}</span>
      <span class="host-switcher-chevron" aria-hidden="true">▾</span>
    </button>
    ${panelMarkup(options)}
  `;
  document.body.append(root);

  const trigger = root.querySelector<HTMLButtonElement>(".host-switcher-trigger");
  const panel = root.querySelector<HTMLElement>("#host-switcher-panel");
  if (trigger === null || panel === null) {
    return;
  }
  const setOpen = (open: boolean) => {
    panel.hidden = !open;
    trigger.setAttribute("aria-expanded", String(open));
  };
  trigger.addEventListener("click", (event) => {
    event.stopPropagation();
    setOpen(panel.hidden);
  });
  const closeOnOutside = (event: MouseEvent) => {
    if (!root.contains(event.target as Node | null)) {
      setOpen(false);
    }
  };
  document.addEventListener("click", closeOnOutside);
  detachPrevious = () => document.removeEventListener("click", closeOnOutside);
  root.addEventListener("keydown", (event) => {
    if (event.key === "Escape") {
      setOpen(false);
      trigger.focus();
    }
  });

  for (const button of root.querySelectorAll<HTMLButtonElement>(".host-switcher-select")) {
    button.addEventListener("click", () => {
      const hostId = button.dataset.hostId;
      if (hostId === undefined) {
        return;
      }
      setOpen(false);
      options.onAction({ kind: "switch", hostId });
    });
  }
  for (const button of root.querySelectorAll<HTMLButtonElement>(".host-switcher-forget")) {
    button.addEventListener("click", () => {
      const hostId = button.dataset.hostId;
      if (hostId === undefined) {
        return;
      }
      options.onAction({ kind: "forget", hostId });
    });
  }

  root
    .querySelector<HTMLFormElement>("#host-switcher-invite")
    ?.addEventListener("submit", (event) => {
      event.preventDefault();
      const form = event.currentTarget as HTMLFormElement;
      const value = String(new FormData(form).get("invite") ?? "").trim();
      options.onAction({ kind: "invite", value });
    });
  root
    .querySelector<HTMLFormElement>("#host-switcher-manual")
    ?.addEventListener("submit", (event) => {
      event.preventDefault();
      const form = event.currentTarget as HTMLFormElement;
      const data = new FormData(form);
      options.onAction({
        kind: "manual",
        host: String(data.get("host") ?? "").trim(),
        sha256: String(data.get("sha256") ?? "").trim(),
        token: String(data.get("token") ?? "").trim(),
      });
    });
}

/** パネル内にエラーを出す。 */
export function showHostSwitcherError(message: string): void {
  const element = document.querySelector<HTMLElement>("#host-switcher-error");
  if (element === null) {
    return;
  }
  element.hidden = false;
  element.textContent = message;
  const panel = document.querySelector<HTMLElement>("#host-switcher-panel");
  if (panel !== null) {
    panel.hidden = false;
  }
}

export function unmountHostSwitcher(): void {
  detachPrevious?.();
  detachPrevious = null;
  document.querySelector(`#${ROOT_ID}`)?.remove();
}
