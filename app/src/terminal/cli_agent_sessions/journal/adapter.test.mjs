import assert from "node:assert/strict";
import test from "node:test";
import { piJournal, apply } from "./adapter.mjs";

const content = text => [{type: "thinking", thinking: "hidden"}, {type: "text", text}];

test("DSH requires a live root turn completed with a visible answer", () => {
  const calls = [];
  let receive;
  apply({on(name, fn) { assert.equal(name, "session/event"); receive = fn; }}, {}, (...args) => calls.push(args));
  const root = {header: {id: "main"}};
  const child = {header: {id: "other", origin: "subagent"}};
  for (const [session, kind] of [[root,"aborted"], [child,"completed"], [root,"completed"]]) {
    const emit = (type, data) => receive(session, {type, data});
    emit("turn/start", {turn: 3});
    for (const kind of ["system", "user"]) {
      emit("user/message", {role:"user", source:{kind}, content:content(kind)});
    }
    emit("assistant/message", {turn:3, message:{role:"assistant", content:content("answer")}});
    emit("turn/end", {turn:3, reason:{kind}});
    emit("turn/end", {turn:3, reason:{kind}});
  }
  assert.deepEqual(calls, [["main","3","user","answer"]]);
});

for (const omp of [true, false]) test(`${omp ? "omp" : "pi"} excludes history and aborted turns`, () => {
  const calls = [];
  const handlers = {};
  piJournal({on(name,fn) { handlers[name] = fn; }}, (...args) => calls.push(args), omp);
  const branch = [{id:"prior", type:"message", message:{role:"user",content:"history"}}];
  const ctx = {hasUI:true, sessionManager: {getSessionId: () => "s", getLeafId: () => branch.at(-1).id, getBranch: () => branch}};
  for (const stopReason of ["aborted","stop"]) {
    if (omp) handlers.before_agent_start({reason:"prompt",prompt:"question"},ctx);
    else handlers.input({source:"interactive",text:"question"},ctx);
    branch.push({id:stopReason, type:"message", message:{role:"user",content:content("question")}});
    branch.push({id:stopReason+"-reply", type:"message", message:{role:"assistant",stopReason,content:content("reply")}});
    handlers[omp ? "agent_end" : "agent_settled"]({},ctx);
    handlers[omp ? "agent_end" : "agent_settled"]({},ctx);
  }
  assert.deepEqual(calls, [["s","stop","question","reply"]]);
});
