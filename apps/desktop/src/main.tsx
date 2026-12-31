import { useEffect, useRef, useState } from "react";
import { createRoot } from "react-dom/client";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import "./style.css";
import { media, Voice, type Playback } from "./voice";

type Rect = { x: number; y: number; w: number; h: number };
type Preview = [Rect, Rect, Rect | null, string];
type Snapshot = {
  image: string;
  scene: {
    bounds: Rect;
    marks: { label: string; rect: Rect; sensitive: boolean }[];
  };
};
type Approval = {
  tier: number;
  summary: string;
  action_id: string;
  timeout_ms: number;
};
type Response = { Snapshot: Snapshot } | { Confirm: Approval } | "Done";

function Overlay() {
  const [preview, set] = useState<Preview>();
  useEffect(() => {
    const off = listen<Preview>("highlight", (e) => set(e.payload));
    return () => {
      void off.then((fn) => fn());
    };
  }, []);
  useEffect(() => {
    if (preview)
      requestAnimationFrame(() =>
        requestAnimationFrame(() => void invoke("painted")),
      );
  }, [preview]);
  if (!preview) return null;
  const [b, from, to, label] = preview;
  const box = (r: Rect) => (
    <rect
      x={r.x}
      y={r.y}
      width={r.w}
      height={r.h}
      rx="6"
      stroke="#2dd4bf"
      strokeWidth="4"
      fill="#2dd4bf33"
      vectorEffect="non-scaling-stroke"
    />
  );
  return (
    <svg
      width="100%"
      height="100%"
      className="fixed inset-0 pointer-events-none"
      viewBox={`${b.x} ${b.y} ${b.w} ${b.h}`}
      preserveAspectRatio="none"
    >
      {box(from)}
      {to && (
        <>
          {box(to)}
          <line
            x1={from.x + from.w / 2}
            y1={from.y + from.h / 2}
            x2={to.x + to.w / 2}
            y2={to.y + to.h / 2}
            stroke="#fbbf24"
            strokeDasharray="9 5"
            strokeWidth="5"
          />
        </>
      )}
      <g
        transform={`translate(${Math.max(b.x, Math.min(from.x, b.x + b.w - 154))} ${Math.max(b.y, from.y - 40)})`}
      >
        <rect width="154" height="40" rx="7" fill="#07212a" />
        <text x="12" y="27" fontSize="19" fill="#99f6e4">
          {label}
        </text>
      </g>
    </svg>
  );
}

function Wizard({
  initial,
  done,
}: {
  initial: boolean;
  done: (enabled: boolean) => void;
}) {
  const [busy, setBusy] = useState(false);
  const [error, fail] = useState("");
  return (
    <form
      className="space-y-5 px-2 pt-4"
      onSubmit={async (e) => {
        e.preventDefault();
        const data = new FormData(e.currentTarget);
        setBusy(true);
        try {
          await invoke("setup_key", {
            key: data.get("key"),
            ollama: data.has("ollama"),
          });
          done(data.has("ollama"));
        } catch (e) {
          fail(String(e));
          setBusy(false);
        }
      }}
    >
      <h1 className="text-3xl font-semibold tracking-tight">Connect Gemini</h1>
      <p>Use your own Google AI Studio key. Free tier limits apply.</p>
      <label>
        1 · Create a key in your browser
        <input
          readOnly
          value="https://aistudio.google.com/apikey"
          onFocus={(e) => e.target.select()}
        />
      </label>
      <label>
        2 · Paste your Gemini API key
        <input
          required
          type="password"
          name="key"
          autoComplete="off"
          placeholder="Gemini API key"
        />
      </label>
      <p className="text-sm">
        OpenDive checks the key with Google, then stores it in Windows
        Credential Manager.
      </p>
      <label>
        <input type="checkbox" name="ollama" defaultChecked={initial} /> Prefer
        local Ollama as a future fallback
      </label>
      <button className="primary w-full" disabled={busy}>
        {busy ? "Checking…" : "Verify and save key"}
      </button>
      <p role="alert">{error}</p>
    </form>
  );
}

function Targets({
  shot,
  run,
}: {
  shot: Snapshot;
  run: (req: unknown) => void;
}) {
  const [mark, choose] = useState(1);
  const [verb, select] = useState("Left");
  const [value, change] = useState("");
  const { bounds: b, marks } = shot.scene;
  const options = marks.map(({ label }, i) => (
    <option key={i} value={i + 1}>
      #{i + 1} · {label}
    </option>
  ));
  return (
    <form
      className="space-y-3"
      onSubmit={(e) => {
        e.preventDefault();
        const action =
          verb === "Type"
            ? { Type: value }
            : verb === "Scroll" || verb === "Drag"
              ? { [verb]: Number(value) }
              : verb;
        run({ Propose: { mark, action } });
      }}
    >
      <div className="max-h-56 overflow-auto rounded-xl bg-black">
        <div className="relative">
          <img
            alt="Foreground app"
            className="w-full"
            src={"data:image/png;base64," + shot.image}
          />
          {marks.map(({ rect: r, label }, i) => (
            <button
              type="button"
              className="mark"
              aria-pressed={i + 1 === mark}
              key={i}
              title={label}
              onClick={() => choose(i + 1)}
              style={{
                left: (100 * (r.x + r.w / 2 - b.x)) / b.w + "%",
                top: (100 * (r.y + r.h / 2 - b.y)) / b.h + "%",
              }}
            >
              {i + 1}
            </button>
          ))}
        </div>
      </div>
      <label>
        Target
        <select value={mark} onChange={(e) => choose(Number(e.target.value))}>
          {options}
        </select>
      </label>
      <label>
        Action
        <select
          value={verb}
          onChange={(e) => {
            select(e.target.value);
            change("");
          }}
        >
          <option value="Left">Left click</option>
          <option value="Right">Right click</option>
          <option value="Double">Double click</option>
          <option>Scroll</option>
          <option value="Drag">Drag and drop</option>
          <option>Type</option>
        </select>
      </label>
      {verb === "Drag" && (
        <label>
          Destination
          <select
            required
            value={value}
            onChange={(e) => change(e.target.value)}
          >
            <option value="">Choose a mark</option>
            {options}
          </select>
        </label>
      )}
      {verb === "Type" && (
        <input
          required
          aria-label="Text"
          type={marks[mark - 1].sensitive ? "password" : "text"}
          placeholder="Text to type"
          autoComplete="off"
          value={value}
          onChange={(e) => change(e.target.value)}
        />
      )}
      {verb === "Scroll" && (
        <input
          required
          aria-label="Wheel ticks"
          placeholder="Wheel ticks (+ up, − down)"
          type="number"
          min="-20"
          max="20"
          value={value}
          onChange={(e) => change(e.target.value)}
        />
      )}
      <button className="primary w-full">Preview action</button>
    </form>
  );
}

function Hud() {
  const [page, show] = useState<"Loading" | "Setup" | "Idle" | "Controls">(
    "Loading",
  );
  const [ollama, fallback] = useState(false);
  const [shot, snapshot] = useState<Snapshot>();
  const [approval, confirm] = useState<Approval>();
  const [busy, working] = useState(false);
  const [error, fail] = useState("");
  const generation = useRef(0);
  const voice = useRef<Voice | undefined>(undefined);
  const [mic, setMic] = useState("Off");
  const [addresses, setAddresses] = useState<string[]>([]);
  const [host, setHost] = useState("");
  const [link, setLink] = useState("Disconnected");
  const [qr, setQr] = useState("");
  const [incoming, receive] = useState("");
  const [remote, finish] = useState<[string,string|null]>();
  const closeMic = () => {
    voice.current?.close();
    voice.current = undefined;
  };
  const toggle = async () => {
    fail("");
    try {
      if (mic === "Phone" || voice.current) {
        closeMic();
        await media("VOICE_STOP");
        setMic("Off");
      } else {
        const session = new Voice();
        voice.current = session;
        setMic("Starting");
        await session.start();
      }
    } catch (e) {
      closeMic();
      setMic("Off");
      fail(String(e));
    }
  };
  const pair = async () => {
    fail("");
    try {
      const [svg, discovery] = await invoke<[string,boolean]>("pair", {host});
      setLink(discovery ? "Scan within 2 minutes" : "Discovery unavailable · scan within 2 minutes");
      setQr("data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg));
    } catch (e) { fail(String(e)); }
  };
  const idle = () => {
    generation.current++;
    snapshot(undefined);
    confirm(undefined);
    working(false);
    fail("");
    show("Idle");
    void invoke("compact", { small: true });
  };
  useEffect(() => {
    void invoke<[boolean, boolean]>("status")
      .then(([saved, local]) => {
        fallback(local);
        if (saved) idle();
        else show("Setup");
      })
      .catch((e) => fail(String(e)));
    void invoke<string[]>("addresses").then((list) => {
      setAddresses(list);
      setHost(list[0] ?? "");
    }).catch((e) => fail(String(e)));
    const subs = [
      listen<Playback>("playback", (e) => voice.current?.play(e.payload)),
      listen<string>("voice-status", ({payload}) => {
        if (payload !== "Desktop") closeMic();
        setMic(payload);
      }),
      listen<string>("link", ({payload}) => {
        setLink(payload);
        setQr("");
        receive("");
      }),
      listen<string>("incoming-text", (e) => receive(e.payload)),
      listen<[string,string|null]>("remote-result", (e) => finish(e.payload)),
    ];
    const off = listen("stopped", () => {
      closeMic();
      setMic("Off");
      setQr("");
      setLink("Disconnected");
      receive("");
      if (generation.current > 0) idle();
    });
    return () => {
      closeMic();
      subs.forEach((sub) => void sub.then((fn) => fn()));
      void off.then((fn) => fn());
    };
  }, []);
  useEffect(() => {
    if (!remote || remote[0] !== approval?.action_id) return;
    if (remote[1]) fail(remote[1]);
    else idle();
    finish(undefined);
  }, [remote,approval]);
  useEffect(() => {
    if (!approval) return;
    const timer = setTimeout(() => void invoke("stop"), approval.timeout_ms);
    return () => clearTimeout(timer);
  }, [approval]);
  const run = async (req: unknown) => {
    const n = ++generation.current;
    working(true);
    fail("");
    confirm(undefined);
    try {
      const result = await invoke<Response>("control", { req });
      if (n !== generation.current) return;
      if (result === "Done") idle();
      else if ("Snapshot" in result) snapshot(result.Snapshot);
      else confirm(result.Confirm);
    } catch (e) {
      if (n === generation.current) {
        fail(String(e));
        snapshot(undefined);
      }
    } finally {
      if (n === generation.current) working(false);
    }
  };
  const small = page === "Idle";
  return (
    <main className="h-screen overflow-auto rounded-[26px] border border-white/10 bg-[#091a24] px-5 text-white">
      <header
        className="flex h-[86px] items-center gap-3"
        data-tauri-drag-region
      >
        <button
          className="orb"
          aria-label="Open controls"
          disabled={!small}
          onClick={() => {
            void invoke("compact", { small: false });
            show("Controls");
          }}
        >
          {[11, 23, 32, 19, 12].map((n) => (
            <i key={n} style={{ height: n }} />
          ))}
        </button>
        <div className="flex-1" data-tauri-drag-region>
          OpenDive
          <div className="text-xs text-teal-200" data-tauri-drag-region>
            {approval
              ? "Waiting for approval"
              : busy
                ? "Working"
                : small
                  ? mic === "Off" ? "Idle · Mic off" : mic
                  : page}
          </div>
        </div>
        {(page === "Controls" || (small && mic !== "Off")) && (
          <button onClick={() => void invoke("stop")}>Stop</button>
        )}
        <button
          aria-label="Close OpenDive"
          onClick={() => void getCurrentWindow().close()}
        >
          ×
        </button>
      </header>
      {page === "Setup" && (
        <Wizard
          initial={ollama}
          done={(enabled) => {
            fallback(enabled);
            idle();
          }}
        />
      )}
      {page === "Controls" &&
        (busy ? (
          <p>Preparing foreground action…</p>
        ) : approval ? (
          <section className="space-y-5">
            <strong className="text-amber-300">
              Tier {approval.tier} ·{" "}
              {approval.tier === 3 ? "Sensitive action" : "State change"}
            </strong>
            <h2 className="break-words text-xl">{approval.summary}</h2>
            <p>
              Check the target before approving. This request expires in 30
              seconds.
            </p>
            <div className="flex gap-3">
              {[false, true].map((approve) => (
                <button
                  key={String(approve)}
                  className={approve ? "primary" : ""}
                  onClick={() =>
                    void run({ Respond: { id: approval.action_id, approve } })
                  }
                >
                  {approve ? "Approve once" : "Deny"}
                </button>
              ))}
            </div>
          </section>
        ) : shot ? (
          <Targets shot={shot} run={run} />
        ) : (
          <section className="space-y-4 pb-4">
            <div className="flex items-center justify-between">
              <strong>Gemini Live · {mic}</strong>
              <button className="primary" onClick={() => void toggle()}>
                {["Desktop","Phone","Starting"].includes(mic) ? "Mute" : "Talk"}
              </button>
            </div>
            <h2 className="font-semibold">Android companion · {link}</h2>
            {qr ? (
              <>
                <img className="mx-auto w-full" src={qr} alt="Private one-time pairing code" />
                <p>Scan only with your phone. Stop revokes access.</p>
              </>
            ) : link === "Connected" ? (
              <div className="space-y-2">
                <button onClick={() => void navigator.clipboard.readText()
                  .then((text) => media("CLIPBOARD_SYNC",{text})).catch((e) => fail(String(e)))}>
                  Send clipboard to phone
                </button>
                {incoming && <>
                  <p className="break-all line-clamp-3">{incoming}</p>
                  <button onClick={() => void navigator.clipboard.writeText(incoming)
                    .then(() => receive("")).catch((e) => fail(String(e)))}>Copy from phone</button>
                </>}
              </div>
            ) : (
              <div className="flex gap-2">
                <select aria-label="Private LAN address" value={host} onChange={(e) => setHost(e.target.value)}>
                  {!addresses.length && <option>No LAN address</option>}
                  {addresses.map((ip) => <option key={ip}>{ip}</option>)}
                </select>
                <button className="shrink-0" disabled={!host} onClick={() => void pair()}>Pair phone</button>
              </div>
            )}
            <h1 className="text-3xl font-semibold">Foreground control</h1>
            <p>
              Place the app you want to control directly behind OpenDive. The
              HUD will hide briefly to capture that window and number its
              controls.
            </p>
            <button className="primary w-full" onClick={() => void run("Scan")}>
              Scan foreground window
            </button>
            <p>Screen previews stay here. Paired phones can review action summaries.</p>
            {link === "Disconnected" && mic === "Off" && <button onClick={() => show("Setup")}>Replace Gemini key</button>}
          </section>
        ))}
      {error && <p role="alert">{error}</p>}
      {page === "Controls" && (
        <p className="mt-4 text-xs">Emergency stop · Ctrl + Shift + Esc</p>
      )}
    </main>
  );
}
const root = document.getElementById("root");
if (!root) throw new Error("Missing root");
createRoot(root).render(location.search === "?overlay" ? <Overlay /> : <Hud />);
