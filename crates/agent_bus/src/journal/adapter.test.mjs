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

import { ampJournal, openCodeJournal } from "./plugins.mjs";

test("Amp ignores side threads, aborted turns and repeated end events", () => {
  const handlers = {}, calls = [], thread = {id:"root"};
  ampJournal({activeThread:{current:thread}, on(name, fn){handlers[name] = fn;}}, (...args)=>calls.push(args));
  const done = {thread, status:"done", messages:[{role:"assistant",content:content("ok")}]};
  for (const status of ["aborted","done"]) {
    handlers["agent.start"]({thread,message:"question"});
    handlers["agent.end"]({...done,thread:{id:"child"}});
    handlers["agent.end"]({...done,status});
    handlers["agent.end"](done);
  }
  assert.equal(calls.length,1);
  assert.deepEqual(calls[0].slice(2),["question","ok"]);
});

test("OpenCode binds final parts to the submitted root message", async () => {
  const calls = [];
  const info = {id:"answer",parentID:"prompt",sessionID:"root",role:"assistant",time:{completed:1},finish:"stop"};
  const session = {
    get:async()=>({data:{id:"root"}}),
    message:async()=>({data:{info,parts:content("ok")}}),
  };
  const hooks = openCodeJournal({client:{session}},(...args)=>calls.push(args));
  await hooks["chat.message"]({sessionID:"root"},{message:{id:"prompt"},parts:content("question")});
  for (const patch of [{parentID:"old"},{finish:"tool-calls"},{},{}]) {
    await hooks.event({event:{type:"message.updated",properties:{info:{...info,...patch}}}});
  }
  assert.deepEqual(calls,[["root","prompt","question","ok"]]);
});

import { auggieJournal } from "./adapter.mjs";

test("Auggie commits visible text from a settled root branch", () => {
  const handlers = {}, calls = [];
  auggieJournal({on(name, fn){handlers[name]=fn;}}, (...args)=>calls.push(args));
  const message = {role:"assistant",stopReason:"stop",content:content("answer")};
  const ctx = {sessionManager:{getSessionId:()=>"root",getBranch:()=>[{type:"message",id:"id",message}]}};
  for (const willRetry of [true,false]) {
    handlers.before_agent_start({userPrompt:"question"},ctx);
    handlers.before_agent_start({prompt:"excluded"},{...ctx,role:"subagent"});
    handlers.agent_end({willRetry,messages:[message]},ctx);
  }
  assert.deepEqual(calls,[["root","id","question","answer"]]);
});

import { openCodeV2Journal } from "./plugins.mjs";

test("OpenCode v2 needs live delivery, a finished text step and successful execution", async () => {
  let submit;
  const calls = [];
  let done;
  const drained = new Promise(resolve => { done = resolve; });
  const sessionID = "root";
  const step = {sessionID,assistantMessageID:"assistant"};
  const dispose = await openCodeV2Journal({
    session: {
      hook: async (name, fn) => { assert.equal(name,"prompt"); submit = fn; },
      get: async () => ({id:sessionID}),
    },
    event: { async *subscribe() {
      try {
        for (const end of ["interrupted","failed","succeeded"]) {
          await submit({sessionID,messageID:end,prompt:{text:"question"}});
          yield {type:"session.inbox.delivered",data:{sessionID,inboxID:end}};
          yield {type:"session.step.started",data:step};
          yield {type:"session.reasoning.ended",data:{...step,text:"hidden"}};
          yield {type:"session.text.ended",data:{...step,ordinal:1,text:"answer"}};
          yield {type:"session.step.ended",data:{...step,finish:"stop"}};
          yield {type:"session.execution."+end,data:{sessionID}};
        }
      } finally { done(); }
    }},
  },(...args)=>calls.push(args));
  await drained;
  dispose();
  assert.deepEqual(calls,[["root","succeeded","question","answer"]]);
});
