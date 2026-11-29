/**
 * 同じ公開入口にある Host の識別子を返す。
 *
 * 接続先は invite の fragment が持つ QUIC の host:port と証明書ハッシュで決まり、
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
  name: string;
  sha256: string;
  token: string;
  valid: boolean;
};

const INVITE_PREFIX = "#/connect";

/** fragment のみを読み、旧形式や重複パラメータを受け付けない。 */
export function parseInviteFragment(hash: string): InviteFragment | null {
  if (!hash.startsWith(INVITE_PREFIX)) return null;
  const params = new URLSearchParams(hash.slice(INVITE_PREFIX.length).replace(/^\?/, ""));
  const keys = [...params.keys()];
  const host = (params.get("host") ?? "").trim();
  const name = (params.get("name") ?? "").trim();
  const sha256 = (params.get("sha256") ?? "").trim();
  const token = (params.get("token") ?? "").trim();
  const valid =
    keys.length === 4 &&
    ["host", "name", "sha256", "token"].every((key) => params.getAll(key).length === 1) &&
    validHostPort(host) &&
    validServerName(name) &&
    /^[0-9a-f]{64}$/i.test(sha256) &&
    /^[0-9a-f]{64}$/i.test(token);
  return { host, name, sha256, token, valid };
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
