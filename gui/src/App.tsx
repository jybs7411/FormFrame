import { useCallback, useEffect, useState } from "react";
import * as api from "./api";
import type { Json } from "./api";
import Inspector from "./Inspector";
import Jobs from "./Jobs";
import Viewer, { type Shown } from "./Viewer";
import "./App.css";

const PREVIEWABLE = /\.(png|jpe?g|mp4|glb|json)$/i;

export default function App() {
  const [domains, setDomains] = useState<Json[]>([]);
  const [root, setRoot] = useState("");
  const [filter, setFilter] = useState("");
  const [op, setOp] = useState("inspect");
  const [job, setJob] = useState("");
  const [shown, setShown] = useState<Shown>({ title: "Output" });
  const [error, setError] = useState("");

  useEffect(() => {
    api.workspace().then(setRoot);
    api.index().then((i) => setDomains(i.domains ?? []), (e) => setError(String(e)));
  }, []);

  const showJob = useCallback((j: Json) => {
    const path = [j.result?.output, j.planned_output].find(
      (p) => typeof p === "string" && PREVIEWABLE.test(p),
    );
    setShown({
      title: `${j.op}: ${j.status}`,
      detail: j,
      path: j.status === "done" ? path : undefined,
      error: j.status === "failed" ? String(j.error ?? "Failed. See the details below.") : undefined,
    });
  }, []);

  return (
    <main>
      <nav>
        <h1>FormFrame Studio</h1>
        <input aria-label="Filter operations" placeholder="Filter operations" value={filter} onChange={(e) => setFilter(e.target.value)} />
        {error && <pre className="error">{error}</pre>}
        <div className="scroll">
          {domains.map((d) => {
            const ops = (d.ops as string[]).filter((o) => o.includes(filter.toLowerCase()));
            return ops.length ? (
              <div key={d.id}>
                <h3>{d.id}</h3>
                {ops.map((o) => (
                  <button key={o} className={o === op ? "on" : ""} onClick={() => setOp(o)}>{o}</button>
                ))}
              </div>
            ) : null;
          })}
        </div>
        <small className="muted" title={root}>Relative paths start at {root}</small>
      </nav>
      <Inspector
        key={op}
        op={op}
        onQueued={setJob}
        onReply={(title, reply) => setShown({ title, detail: reply })}
      />
      <div className="right">
        <Viewer shown={shown} onOpen={(path) => setShown({ title: "Output", path })} />
        <Jobs selected={job} onSelect={setJob} onJob={showJob} />
      </div>
    </main>
  );
}
