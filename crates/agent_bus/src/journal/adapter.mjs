import { spawnSync } from "node:child_process";

function text(message) {
  if (typeof message?.content === "string") return message.content;
  if (!Array.isArray(message?.content)) return "";
  return message.content
    .filter(part => part?.type === "text" && typeof part.text === "string")
    .map(part => part.text).join("\n");
}

function publish(session_id, turn_id, user, assistant) {
  if (!session_id || !turn_id || !user?.trim() || !assistant?.trim()) return;
  const input = JSON.stringify({session_id, turn_id, user, assistant});
  if (Buffer.byteLength(input) > 1048576) return;
  const result = spawnSync(process.env.WARPAI_JOURNAL_BIN, ["journal", "hook"], {
    input, timeout: 15000, windowsHide: true, stdio: ["pipe", "ignore", "ignore"],
  });
  if (result.status !== 0) console.error("Warpai Journal could not record this turn.");
}

// DSH Cordis plugin. Replay of pre-launch history is deliberately excluded.
export const name = "warpai-journal";
export function apply(ctx, _config, send = publish) {
  const active = new WeakMap();
  ctx.on("session/event", (session, {type, data}) => {
    if (session.header.origin === "subagent" || session.header.parentSession) return;
    if (type === "turn/start" && Number.isSafeInteger(data.turn)) {
      active.set(session, {turn: data.turn, prompts: []});
      return;
    }
    const pair = active.get(session);
    if (!pair) return;
    if (type === "user/message" && data.role === "user" && data.source?.kind === "user") {
      pair.prompts.push(text(data));
    } else if (type === "assistant/message" && data.turn === pair.turn) {
      pair.reply = data.message?.role === "assistant" ? text(data.message) : "";
    } else if (type === "turn/end") {
      active.delete(session);
      if (pair.turn === data.turn && data.reason?.kind === "completed" && pair.reply && pair.prompts.length) {
        send(session.header.id, String(pair.turn), pair.prompts.join("\n"), pair.reply);
      }
    }
  });
}

// Pi extension. The input cursor excludes earlier turns on resume.
export function piJournal(pi, send = publish, omp = false) {
  let pending;
  pi.on(omp ? "before_agent_start" : "input", (event, ctx) => {
    const visible = omp ? ctx.hasUI && event.reason === "prompt" : event.source === "interactive";
    pending = visible
      ? {session: ctx.sessionManager.getSessionId(), leaf: ctx.sessionManager.getBranch().at(-1)?.id, prompt: omp ? event.prompt : event.text}
      : undefined;
  });
  pi.on(omp ? "agent_end" : "agent_settled", (_, ctx) => {
    const input = pending;
    pending = undefined;
    if (!input || input.session !== ctx.sessionManager.getSessionId()) return;
    const branch = ctx.sessionManager.getBranch();
    const start = input.leaf ? branch.findIndex(entry => entry.id === input.leaf) + 1 : 0;
    if (input.leaf && !start) return;
    const messages = branch.slice(start).filter(entry => entry.type === "message");
    const users = messages.filter(entry => entry.message.role === "user");
    const last = messages.at(-1)?.message;
    if (users.length === 1 && text(users[0].message) === input.prompt &&
        last?.role === "assistant" && last.stopReason === "stop") {
      send(input.session, users[0].id, input.prompt, text(last));
    }
  });
}

export function auggieJournal(api, send = publish) {
  const pending = new Map();
  api.on("before_agent_start", (event, ctx) => {
    if (ctx.role === "subagent") return;
    const id = ctx.sessionManager.getSessionId();
    pending.set(id, event.userPrompt ?? event.prompt);
  });
  api.on("agent_end", (event, ctx) => {
    if (ctx.role === "subagent") return;
    const id = ctx.sessionManager.getSessionId();
    const user = pending.get(id);
    pending.delete(id);
    const last = event.messages?.at(-1);
    if (!user || event.willRetry || last?.role !== "assistant" || last.stopReason !== "stop") return;
    const entry = ctx.sessionManager.getBranch().at(-1);
    if (entry?.type === "message" && entry.message.role === "assistant" && text(entry.message) === text(last)) {
      send(id, entry.id, user, text(last));
    }
  });
}

export default function register(pi) {
  if (process.env.WARPAI_JOURNAL_PROVIDER === "auggie") return auggieJournal(pi);
  piJournal(pi, publish, process.env.WARPAI_JOURNAL_PROVIDER === "omp");
}
