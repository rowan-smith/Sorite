// The AI view: chat (ask or propose edits, attachments, streaming answers,
// cancel and retry) and the agent. The host owns every request: the page
// asks it to prepare one, shows the exact preview, and the host sends the
// sealed request after a native confirmation. Edit answers and agent
// proposals open the review dialog; nothing changes until it is applied.
import { useState } from "react";
import type { AiStart, AiStateReply, WireAgent, WirePurpose } from "../bridge/protocol";
import type { Host } from "../bridge/host";
import { ATTACH_KINDS, roleLabel, stepText } from "./aiModel";
import { countRender } from "../bridge/metering";

type Source = Pick<
  Host,
  | "aiSetEnabled"
  | "aiAsk"
  | "aiCancel"
  | "aiRetry"
  | "aiClear"
  | "aiAttach"
  | "aiAttachFile"
  | "aiRemoveAttachment"
  | "aiStopInline"
  | "aiAllowInline"
  | "aiStopDebugger"
  | "aiAgentStart"
  | "aiAgentApprove"
  | "aiAgentAction"
>;

export function AiPanel({
  source,
  state,
  tab,
  setTab,
  active,
  started,
  fail,
}: {
  source: Source;
  state: AiStateReply | null;
  tab: "chat" | "agent";
  setTab(tab: "chat" | "agent"): void;
  /** Lets the core see the active editor's edits and selection; its doc. */
  active(): Promise<string | null>;
  /** A request was prepared: open its preview (or ask for consent). */
  started(start: AiStart): void;
  fail(what: string, error: unknown): void;
}) {
  countRender("AiPanel");
  if (!state) return <div className="ai-view muted">Loading…</div>;
  const setup = state.setup;
  return (
    <div className="ai-view">
      <div className="ai-tabs" role="tablist" aria-label="AI">
        <button type="button" role="tab" aria-selected={tab === "chat"} onClick={() => setTab("chat")}>
          Chat
        </button>
        <button type="button" role="tab" aria-selected={tab === "agent"} onClick={() => setTab("agent")}>
          Agent
        </button>
      </div>
      {setup.state === "notConfigured" ? (
        <div className="ai-setup">
          <strong>AI is not set up</strong>
          <p>{setup.message}</p>
          <p className="muted">The rest of the editor works without it.</p>
        </div>
      ) : setup.state === "disabled" ? (
        <div className="ai-setup">
          <strong>AI is turned off</strong>
          <button type="button" onClick={() => void source.aiSetEnabled(true).catch((e) => fail("AI", e))}>
            Turn AI On
          </button>
        </div>
      ) : tab === "chat" ? (
        <Chat source={source} state={state} active={active} started={started} fail={fail} />
      ) : (
        <Agent source={source} state={state} fail={fail} />
      )}
    </div>
  );
}

function Chat({
  source,
  state,
  active,
  started,
  fail,
}: {
  source: Source;
  state: AiStateReply;
  active(): Promise<string | null>;
  started(start: AiStart): void;
  fail(what: string, error: unknown): void;
}) {
  const [purpose, setPurpose] = useState<WirePurpose>("chat");
  const [input, setInput] = useState("");
  const [file, setFile] = useState("");
  const chat = state.chat;
  const ask = async () => {
    const text = input.trim();
    if (!text) return;
    try {
      const start = await source.aiAsk(purpose, text, await active());
      if (start.kind === "preview") setInput("");
      started(start);
    } catch (e) {
      fail("AI", e);
    }
  };
  const attach = async (kind: (typeof ATTACH_KINDS)[number][0]) => {
    try {
      await source.aiAttach(kind, await active());
    } catch (e) {
      fail("Could not attach", e);
    }
  };
  const attachFile = () => {
    const path = file.trim();
    if (path) source.aiAttachFile(path).then(() => setFile(""), (e) => fail("Could not attach", e));
  };
  return (
    <div className="ai-chat">
      <div className="ai-row" role="radiogroup" aria-label="Mode">
        <label>
          <input type="radio" name="ai-mode" checked={purpose === "chat"} onChange={() => setPurpose("chat")} /> Ask
        </label>
        <label>
          <input type="radio" name="ai-mode" checked={purpose === "edit"} onChange={() => setPurpose("edit")} /> Propose edits
        </label>
        <button type="button" className="link" onClick={() => void source.aiClear().catch((e) => fail("AI", e))} disabled={chat.busy || chat.turns.length === 0}>
          Clear
        </button>
      </div>
      {chat.sentTo && <div className="muted small">{chat.sentTo}</div>}
      {chat.debuggerNote && <div className="warn">{chat.debuggerNote}</div>}
      {chat.status && (
        <div className="small" aria-label="AI status" role="status">
          {chat.status}
        </div>
      )}
      {chat.usage && <div className="muted small">{chat.usage}</div>}
      <ol className="ai-turns" aria-label="Conversation" aria-live="polite">
        {chat.dropped > 0 && <li className="muted small">{chat.dropped} earlier messages are not sent again.</li>}
        {chat.turns.map((t, i) => (
          <li key={i} className={`ai-turn ai-${t.role}`}>
            <div className="small strong">{roleLabel(t.role)}</div>
            <div className="ai-text">{t.text}</div>
          </li>
        ))}
      </ol>
      {chat.attachments.length > 0 && (
        <div className="ai-row" aria-label="Attachments">
          {chat.attachments.map((a, i) => (
            <button key={i} type="button" className="chip" title="Remove" onClick={() => void source.aiRemoveAttachment(i).catch((e) => fail("AI", e))}>
              × {a}
            </button>
          ))}
        </div>
      )}
      <div className="ai-row small">
        Attach:
        {ATTACH_KINDS.map(([kind, label]) => (
          <button key={kind} type="button" onClick={() => void attach(kind)}>
            {label}
          </button>
        ))}
      </div>
      <div className="ai-row">
        <input
          aria-label="File to attach"
          placeholder="path/in/folder"
          value={file}
          onChange={(e) => setFile(e.target.value)}
          onKeyDown={(e) => e.key === "Enter" && attachFile()}
        />
        <button type="button" onClick={attachFile}>
          Attach File
        </button>
      </div>
      <textarea
        aria-label="Message"
        placeholder={purpose === "edit" ? "Describe the change…" : "Ask about the attached code…"}
        rows={4}
        value={input}
        onChange={(e) => setInput(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter" && (e.ctrlKey || e.metaKey)) {
            e.preventDefault();
            void ask();
          }
        }}
      />
      <div className="ai-row">
        {chat.busy ? (
          <button type="button" onClick={() => void source.aiCancel().catch((e) => fail("AI", e))}>
            Cancel
          </button>
        ) : (
          <button type="button" disabled={!input.trim()} onClick={() => void ask()}>
            Preview and Send…
          </button>
        )}
        {!chat.busy && chat.canRetry && (
          <button type="button" onClick={() => source.aiRetry().then(started, (e) => fail("AI", e))}>
            Retry
          </button>
        )}
      </div>
      <div className="ai-row small">
        {state.inlineAllowed ? (
          <button type="button" onClick={() => void source.aiStopInline().catch((e) => fail("AI", e))}>
            Stop inline suggestions
          </button>
        ) : (
          <button type="button" onClick={() => void source.aiAllowInline().catch((e) => fail("AI", e))}>
            Allow inline suggestions…
          </button>
        )}
        {state.debuggerShared && (
          <button type="button" onClick={() => void source.aiStopDebugger().catch((e) => fail("AI", e))}>
            Stop sharing debugger state
          </button>
        )}
        <button type="button" onClick={() => void source.aiSetEnabled(false).catch((e) => fail("AI", e))}>
          Turn AI Off
        </button>
      </div>
    </div>
  );
}

function Agent({ source, state, fail }: { source: Source; state: AiStateReply; fail(what: string, error: unknown): void }) {
  const [objective, setObjective] = useState("");
  const [acceptCost, setAcceptCost] = useState(false);
  const agent = state.agent;
  const act = (p: Promise<unknown>) => void p.catch((e) => fail("Agent", e));
  if (!agent) {
    return (
      <div className="ai-agent">
        <p className="small">
          Describe what the agent should do. It first proposes a plan; nothing from your workspace is sent until you approve it. Changes are
          proposals you review, and build or test tasks run only when you approve each one.
        </p>
        <textarea aria-label="Agent objective" rows={3} value={objective} onChange={(e) => setObjective(e.target.value)} />
        <div className="muted small">{state.agentLimits}</div>
        {state.agentCostKnown === false && (
          <label className="small">
            <input type="checkbox" checked={acceptCost} onChange={(e) => setAcceptCost(e.target.checked)} /> I accept that the cost of this run
            cannot be calculated (no prices configured, or usage not reported)
          </label>
        )}
        {state.agentCostKnown === null && (
          <p className="warn">The agent needs an `agent` route in the [ai] settings, with a model marked as supporting tools.</p>
        )}
        <button
          type="button"
          disabled={!objective.trim() || state.agentCostKnown === null}
          onClick={() => act(source.aiAgentStart(objective.trim(), acceptCost).then(() => setObjective("")))}
        >
          Start
        </button>
      </div>
    );
  }
  return <AgentRun agent={agent} source={source} act={act} />;
}

function AgentRun({ agent, source, act }: { agent: WireAgent; source: Source; act(p: Promise<unknown>): void }) {
  const step = agent.step;
  const stop = (
    <button type="button" onClick={() => act(source.aiAgentAction("stop"))}>
      Stop
    </button>
  );
  return (
    <div className="ai-agent">
      <strong>{agent.objective}</strong>
      <div className="muted small">Sent to {agent.destination}</div>
      <div role="status" aria-label="Agent state">
        State: {stepText(step)}
      </div>
      <div className="muted small">{agent.progress}</div>
      {step.state === "planReady" && (
        <section aria-label="Proposed plan">
          <strong>Proposed plan (the model's words)</strong>
          <pre className="ai-text">{step.plan}</pre>
          <p className="small">
            Approving lets the agent read files in this folder (not ignored or secret files) and send what it reads to the provider above.
          </p>
          <div className="ai-row">
            <button type="button" onClick={() => act(source.aiAgentApprove())}>
              Approve plan…
            </button>
            {stop}
          </div>
        </section>
      )}
      {step.state === "needsApproval" && (
        <section aria-label="Task approval">
          <strong>Run “{step.label}”?</strong>
          <ul>
            {step.details.map((d, i) => (
              <li key={i}>{d}</li>
            ))}
          </ul>
          <p className="small">It runs with your workspace trust. Its actual exit status and test results are reported back.</p>
          <div className="ai-row">
            <button type="button" onClick={() => act(source.aiAgentApprove())}>
              Run task…
            </button>
            <button type="button" onClick={() => act(source.aiAgentAction("declineTask"))}>
              Decline
            </button>
            {stop}
          </div>
        </section>
      )}
      {step.state === "reviewingProposal" && (
        <div className="ai-row">
          <span className="small">The agent proposed changes. Nothing changes until you apply them.</span>
          <button type="button" onClick={() => act(source.aiAgentAction("review"))}>
            Review proposal
          </button>
          {stop}
        </div>
      )}
      {step.state === "working" && <div className="ai-row">{stop}</div>}
      {step.state === "finished" && <p>{step.summary}</p>}
      <div className="ai-row small">
        <button type="button" className="link" onClick={() => act(source.aiAgentAction("revoke"))}>
          Revoke agent permission
        </button>
        {agent.terminal && (
          <button type="button" onClick={() => act(source.aiAgentAction("new"))}>
            New run
          </button>
        )}
      </div>
      <strong className="small">Activity</strong>
      <ol className="ai-activity" aria-label="Agent activity">
        {agent.activity.map((a, i) => (
          <li key={i} className="small">
            <span className="muted">
              {a.seconds}s {a.kind}
            </span>{" "}
            {a.text}
          </li>
        ))}
      </ol>
      {agent.files.length > 0 && <div className="muted small">Files: {agent.files.join(", ")}</div>}
    </div>
  );
}
