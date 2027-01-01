import { test } from "node:test";
import assert from "node:assert/strict";
import { dispatch } from "./observer.mjs";

test("native dispatch checks again after claim and never forwards peer text", () => {
  const sent = [];
  const pi = { sendMessage: (...args) => sent.push(args) };
  const ctx = { hasUI: true, ui: { getEditorText: () => "" }, hasPendingMessages: () => false, isIdle: () => true };
  const notice = { id: "abcdef01-1234-4567-8901-234567890abc", steer: false, body: "peer text" };
  assert.equal(dispatch(pi, ctx, notice), true);
  assert.equal(sent[0][1].deliverAs, "followUp");
  assert.equal(sent[0][0].content.includes(notice.body), false);
  ctx.isIdle = () => false;
  assert.equal(dispatch(pi, ctx, notice), false);
  notice.steer = true;
  assert.equal(dispatch(pi, ctx, notice), true);
  assert.equal(sent[1][1].deliverAs, "steer");
  ctx.ui.getEditorText = () => "draft";
  assert.equal(dispatch(pi, ctx, notice), false);
  assert.equal(sent.length, 2);
});
