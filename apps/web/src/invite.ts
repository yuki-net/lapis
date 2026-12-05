/**
 * 同じ公開入口にある Host の識別子を返す。
 *
 * 接続先は invite の fragment が持つ WebSocket の host:port で決まり、
 * ここで返す値は credential の保存キーと表示に使うだけ。
 */
export function hostIdentity(pageUrl: string): string {
  const url = new URL(pageUrl);
  if (url.protocol !== "http:" && url.protocol !== "https:") {
    throw new Error("Web の URL が不正です");
  }
  url.pathname = "/";
  url.search = "";
  url.hash = "";
  return url.toString();
}

export type InviteFragment = {
  host: string;
  token: string;
  /** 証明書の SHA-256 指紋。リンクに載っていれば保持する。 */
  sha256: string;
  valid: boolean;
};

/** アプリ用の scheme。Desktop と同じ query を受ける。 */
const SCHEME_PREFIX = "snowfairy://connect";
const INVITE_PREFIX = "#/connect";
const KNOWN_KEYS = ["host", "token", "sha256"];

/** ページの fragment だけを受け付ける。 */
export function parseInviteFragment(hash: string): InviteFragment | null {
  if (!hash.startsWith(INVITE_PREFIX)) return null;
  return parseInviteQuery(hash.slice(INVITE_PREFIX.length));
}

/**
 * アプリ用の scheme とページの fragment のどちらも受け付ける。
 *
 * 発行するリンクは 1 本で、Desktop アプリは scheme として開き、Web クライアントは
 * 同じ query をここで受け取ってページの fragment として扱う。
 */
export function parseInviteLink(input: string): InviteFragment | null {
  const trimmed = input.trim();
  if (trimmed.startsWith(SCHEME_PREFIX)) {
    return parseInviteQuery(trimmed.slice(SCHEME_PREFIX.length));
  }
  return parseInviteFragment(trimmed);
}

/**
 * 解析済みの招待をページの fragment へ戻す。
 *
 * Desktop が発行する scheme の query と同じ表記にするため、値は encode しない。
 */
export function inviteFragment(invite: InviteFragment): string {
  const query = [`host=${invite.host}`, `token=${invite.token}`];
  if (invite.sha256 !== "") query.push(`sha256=${invite.sha256}`);
  return `${INVITE_PREFIX}?${query.join("&")}`;
}

/** query の形（`?host=…&token=…&sha256=…`）を読む。 */
function parseInviteQuery(query: string): InviteFragment | null {
  const params = new URLSearchParams(query.replace(/^\?/, ""));
  const keys = [...params.keys()];
  const host = (params.get("host") ?? "").trim();
  const token = (params.get("token") ?? "").trim();
  const sha256 = (params.get("sha256") ?? "").trim().toLowerCase();
  const valid =
    keys.every((key) => KNOWN_KEYS.includes(key)) &&
    KNOWN_KEYS.every((key) => params.getAll(key).length <= 1) &&
    validHostPort(host) &&
    /^[0-9a-f]{64}$/i.test(token) &&
    (sha256 === "" || /^[0-9a-f]{64}$/.test(sha256));
  return { host, token, sha256, valid };
}

function validHostPort(value: string): boolean {
  let host: string;
  let portText: string;
  if (value.startsWith("[")) {
    const end = value.indexOf("]");
    if (end < 0 || value[end + 1] !== ":") return false;
    host = value.slice(0, end + 1);
    portText = value.slice(end + 2);
    if (portText.includes(":")) return false;
    try {
      new URL(`http://${host}/`);
    } catch {
      return false;
    }
    if (host === "[::]") return false;
  } else {
    const separator = value.lastIndexOf(":");
    if (separator <= 0) return false;
    host = value.slice(0, separator);
    portText = value.slice(separator + 1);
    if (host.includes(":")) return false;
    if (!validServerName(host)) return false;
    if (host === "0.0.0.0") return false;
  }
  // Wasm 側は `host:port` を u16 として読むため、指数表記や符号は遷移前に弾く。
  if (!/^[0-9]+$/.test(portText)) return false;
  const port = Number(portText);
  return Number.isInteger(port) && port > 0 && port <= 65535;
}

function validServerName(value: string): boolean {
  return (
    value.length > 0 &&
    value.length <= 253 &&
    value.split(".").every(
      (label) =>
        label.length > 0 &&
        label.length <= 63 &&
        /^[0-9a-z-]+$/i.test(label) &&
        !label.startsWith("-") &&
        !label.endsWith("-"),
    )
  );
}

/** 招待での再登録は失効済み端末と異なる ID を発行する。 */
export function selectClientId(token: string | null, saved: string | null, create: () => string): string {
  return token !== null ? create() : saved ?? create();
}
