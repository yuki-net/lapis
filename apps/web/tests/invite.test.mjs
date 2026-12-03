import { strict as assert } from "node:assert";
import { test } from "node:test";
import { hostIdentity, parseInviteFragment, selectClientId } from "../src/invite.ts";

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

test("招待は host/name/sha256/token をすべて持つ fragment だけを受け付ける", () => {
  const token = "ab".repeat(32);
  const sha256 = "07".repeat(32);
  const valid = `#/connect?host=100.64.1.2:4787&name=snowfairy-host&sha256=${sha256}&token=${token}`;
  assert.deepEqual(parseInviteFragment(valid), {
    host: "100.64.1.2:4787",
    name: "snowfairy-host",
    sha256,
    token,
    valid: true,
  });
  assert.equal(
    parseInviteFragment(`#/connect?host=[::1]:4787&name=snowfairy-host&sha256=${sha256}&token=${token}`)
      .valid,
    true,
  );
  // 項目の順序は問わない。
  assert.equal(
    parseInviteFragment(`#/connect?token=${token}&sha256=${sha256}&name=snowfairy-host&host=127.0.0.1:4787`)
      .valid,
    true,
  );
  // fragment 以外、旧形式、欠落、重複、未知項目、値の不正は受け付けない。
  assert.equal(
    parseInviteFragment(`/connect?host=127.0.0.1:4787&name=snowfairy-host&sha256=${sha256}&token=${token}`),
    null,
  );
  assert.equal(parseInviteFragment(`#/invite?token=${token}`), null);
  assert.equal(parseInviteFragment(`#/connect?name=snowfairy-host&sha256=${sha256}&token=${token}`).valid, false);
  assert.equal(
    parseInviteFragment(`#/connect?host=127.0.0.1:4787&host=127.0.0.1:4788&name=snowfairy-host&sha256=${sha256}&token=${token}`)
      .valid,
    false,
  );
  assert.equal(
    parseInviteFragment(`#/connect?host=127.0.0.1:4787&name=snowfairy-host&sha256=${sha256}&token=${token}&workspace=old`)
      .valid,
    false,
  );
  assert.equal(
    parseInviteFragment(`#/connect?host=0.0.0.0:4787&name=snowfairy-host&sha256=${sha256}&token=${token}`)
      .valid,
    false,
  );
  assert.equal(
    parseInviteFragment(`#/connect?host=127.0.0.1:0&name=snowfairy-host&sha256=${sha256}&token=${token}`)
      .valid,
    false,
  );
  assert.equal(
    parseInviteFragment(`#/connect?host=127.0.0.1:4787&name=snowfairy-host&sha256=${sha256}&token=short`)
      .valid,
    false,
  );
  assert.equal(parseInviteFragment("#/t/123"), null);
});
