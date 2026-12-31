import { spawnSync } from "node:child_process";
import { randomUUID } from "node:crypto";

function visible(parts) {
  return parts?.filter(p => p.type === "text" && !p.synthetic && !p.ignored && typeof p.text === "string")
    .map(p => p.text).join("\n");
}

function publish(session_id, turn_id, user, assistant) {
  if (!process.env.WARPAI_JOURNAL_RUN || !session_id || !turn_id || !user?.trim() || !assistant?.trim()) return;
  const input = JSON.stringify({ session_id, turn_id, user, assistant });
  if (Buffer.byteLength(input) > 1048576) return;
  const result = spawnSync(WARPAI_BINARY, ["journal", "hook"], {
    input, timeout: 15000, windowsHide: true, stdio: ["pipe", "ignore", "ignore"],
  });
  if (result.status !== 0) console.error("Warpai Journal could not record this turn.");
}

export function ampJournal(amp, send = publish) {
  let pending;
  amp.on("agent.start", event => {
    if (event.thread.id === amp.activeThread.current?.id) {
      pending = { id: event.thread.id, prompt: event.message, turn: randomUUID() };
    }
  });
  amp.on("agent.end", event => {
    if (!pending || pending.id !== event.thread.id) return;
    const { id, turn, prompt } = pending;
    pending = undefined;
    const last = event.messages?.at(-1);
    if (id !== amp.activeThread.current?.id || event.status !== "done" || last?.role !== "assistant") return;
    const answer = visible(last.content);
    if (answer && prompt) send(id, turn, prompt, answer);
  });
}

export function openCodeJournal({ client }, send = publish) {
  const pending = new Map();
  return {
    "chat.message": async ({ sessionID }, { message, parts }) => {
      pending.delete(sessionID);
      const prompt = visible(parts);
      if (message?.id && prompt) pending.set(sessionID, { id: message.id, prompt });
    },
    event: async ({ event }) => {
      const { info, sessionID } = event.properties;
      if (event.type === "session.error") pending.delete(sessionID);
      if (event.type !== "message.updated" || info.role !== "assistant") return;
      const pair = pending.get(info.sessionID);
      if (!pair || pair.id !== info.parentID || !info.time?.completed) return;
      if (info.error) return void pending.delete(info.sessionID);
      if (info.finish !== "stop") return;
      pending.delete(info.sessionID);
      try {
        const path = { id: info.sessionID };
        const session = (await client.session.get({ path })).data;
        if (!session || session.parentID || session.id !== info.sessionID) return;
        const reply = (await client.session.message({ path: {...path, messageID: info.id} })).data;
        if (reply?.info?.id !== info.id || reply.info.parentID !== pair.id) return;
        const answer = visible(reply.parts);
        if (answer) send(info.sessionID, pair.id, pair.prompt, answer);
      } catch {
        console.error("Warpai Journal could not read this reply.");
      }
    },
  };
}

// V2 streams text and reasoning separately. Wait for the execution result after the final step.
export async function openCodeV2Journal(ctx, send = publish) {
  const controller = new AbortController();
  const pending = new Map();
  await ctx.session.hook("prompt", async ({ sessionID, messageID, prompt }) => {
    pending.delete(sessionID);
    if (!messageID || !prompt.text?.trim()) return;
    try {
      const session = await ctx.session.get({sessionID});
      if (session.id === sessionID && !session.parentID) {
        pending.set(sessionID, { id: messageID, prompt: prompt.text });
      }
    } catch {
      console.error("Warpai Journal could not verify this session.");
    }
  });
  const consume = async () => {
    for await (const { type, data } of ctx.event.subscribe({ signal: controller.signal })) {
      const id = data?.sessionID;
      const turn = pending.get(id);
      if (!turn) continue;
      if (type === "session.inbox.delivered") {
        if (data.inboxID !== turn.id) pending.delete(id);
        else turn.live = true;
      } else if (["session.inbox.cancelled", "session.execution.interrupted", "session.execution.failed", "session.deleted"].includes(type)) {
        pending.delete(id);
      } else if (!turn.live) {
        continue;
      } else if (type === "session.step.started") {
        turn.step = data.assistantMessageID;
        turn.text = new Map();
        turn.complete = false;
      } else if (type === "session.execution.succeeded") {
        pending.delete(id);
        if (!turn.complete) continue;
        const answer = [...turn.text].sort(([a], [b]) => a - b).map(([, value]) => value).join("\n");
        if (answer.trim()) send(id, turn.id, turn.prompt, answer);
      } else if (turn.step && turn.step === data.assistantMessageID) {
        if (type === "session.text.ended" && typeof data.text === "string") {
          turn.text.set(data.ordinal, data.text);
        } else if (type === "session.step.ended") {
          turn.complete = data.finish === "stop";
        } else if (type === "session.step.failed") {
          turn.complete = false;
        }
      }
    }
  };
  void consume().catch(() => {
    if (!controller.signal.aborted) console.error("Warpai Journal subscription stopped.");
  });
  return () => controller.abort();
}
