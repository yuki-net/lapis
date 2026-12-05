import { strict as assert } from "node:assert";
import { test } from "node:test";
import {
  hostIdentity,
  inviteFragment,
  parseInviteFragment,
  parseInviteLink,
  selectClientId,
} from "../src/invite.ts";

test("Host の識別子は同じ公開入口の Origin だけを持ち、招待情報を送らない", () => {
  assert.equal(
    hostIdentity("http://100.64.0.1:4747/#/connect?host=100.64.0.1:4787"),
    "http://100.64.0.1:4747/",
  );
  assert.equal(
    hostIdentity("https://snowfairy.example/host/workspace?backend=webgl#/connect?token=secret"),
    "https://snowfairy.example/",
  );
  assert.throws(() => hostIdentity("file:///index.html"));
});

test("招待による再登録だけ新しい端末 ID を使う", () => {
  assert.equal(selectClientId("token", "old-device", () => "new-device"), "new-device");
  assert.equal(selectClientId(null, "old-device", () => "new-device"), "old-device");
  assert.equal(selectClientId(null, null, () => "new-device"), "new-device");
});

test("招待は host/token と任意の sha256 を持つ link だけを受け付ける", () => {
  const token = "ab".repeat(32);
  const sha256 = "cd".repeat(32);
  const fragment = `#/connect?host=100.64.1.2:4787&token=${token}&sha256=${sha256}`;
  assert.deepEqual(parseInviteFragment(fragment), {
    host: "100.64.1.2:4787",
    token,
    sha256,
    valid: true,
  });
  // 指紋が無いリンクは、そのままでは接続に使わない値として受ける。
  assert.deepEqual(parseInviteFragment(`#/connect?host=100.64.1.2:4787&token=${token}`), {
    host: "100.64.1.2:4787",
    token,
    sha256: "",
    valid: true,
  });
  assert.equal(
    parseInviteFragment(`#/connect?host=[::1]:4787&token=${token}&sha256=${sha256}`).valid,
    true,
  );
  // 項目の順序は問わない。
  assert.equal(
    parseInviteFragment(`#/connect?sha256=${sha256}&token=${token}&host=127.0.0.1:4787`).valid,
    true,
  );
  // fragment 以外、旧形式、欠落、重複、未知項目、値の不正は受け付けない。
  assert.equal(parseInviteFragment(`/connect?host=127.0.0.1:4787&token=${token}`), null);
  assert.equal(parseInviteFragment(`#/invite?token=${token}`), null);
  assert.equal(parseInviteFragment(`#/connect?token=${token}`).valid, false);
  assert.equal(
    parseInviteFragment(`#/connect?host=127.0.0.1:4787&host=127.0.0.1:4788&token=${token}`).valid,
    false,
  );
  assert.equal(
    parseInviteFragment(`#/connect?host=127.0.0.1:4787&name=snowfairy-host&token=${token}`).valid,
    false,
  );
  assert.equal(
    parseInviteFragment(`#/connect?host=0.0.0.0:4787&token=${token}`).valid,
    false,
  );
  assert.equal(
    parseInviteFragment(`#/connect?host=127.0.0.1:4787&token=${token}&sha256=short`).valid,
    false,
  );
  // Wasm が u16 として読めないポート表記は、遷移前に拒否する。
  assert.equal(
    parseInviteFragment(`#/connect?host=127.0.0.1:1e3&token=${token}`).valid,
    false,
  );
  assert.equal(
    parseInviteFragment(`#/connect?host=127.0.0.1:0x10&token=${token}`).valid,
    false,
  );
  assert.equal(parseInviteFragment(`#/connect?host=127.0.0.1:0&token=${token}`).valid, false);
  assert.equal(
    parseInviteFragment(`#/connect?host=127.0.0.1:4787&token=short`).valid,
    false,
  );
  assert.equal(parseInviteFragment("#/t/123"), null);
});

test("アプリ用の scheme とページの fragment は同じ query として読む", () => {
  const token = "ab".repeat(32);
  const sha256 = "cd".repeat(32);
  const query = `host=100.64.1.2:4787&token=${token}&sha256=${sha256}`;
  const scheme = parseInviteLink(`snowfairy://connect?${query}`);
  assert.deepEqual(scheme, parseInviteLink(`#/connect?${query}`));
  assert.equal(scheme?.valid, true);
  // 前後の空白は落とす。
  assert.equal(parseInviteLink(`  snowfairy://connect?${query}  `)?.valid, true);
  // ページ URL 全体や、scheme の無い query は受け付けない。
  assert.equal(parseInviteLink(`http://127.0.0.1:4747/#/connect?${query}`), null);
  assert.equal(parseInviteLink(`connect?${query}`), null);
  assert.equal(parseInviteLink(""), null);
});

test("解析した招待はページの fragment へ戻せる", () => {
  const token = "ab".repeat(32);
  const sha256 = "cd".repeat(32);
  assert.equal(
    inviteFragment({
      host: "100.64.1.2:4787",
      token,
      sha256,
      valid: true,
    }),
    `#/connect?host=100.64.1.2:4787&token=${token}&sha256=${sha256}`,
  );
  assert.equal(
    inviteFragment({ host: "127.0.0.1:4787", token, sha256: "", valid: true }),
    `#/connect?host=127.0.0.1:4787&token=${token}`,
  );
});
