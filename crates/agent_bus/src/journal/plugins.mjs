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
