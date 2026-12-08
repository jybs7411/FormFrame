import { useEffect, useState } from "react";
import * as api from "./api";
import type { Json } from "./api";

type Props = { selected: string; onSelect: (id: string) => void; onJob: (job: Json) => void };

export default function Jobs({ selected, onSelect, onJob }: Props) {
  const [jobs, setJobs] = useState<Json[]>([]);
  const [error, setError] = useState("");

  useEffect(() => {
    let stopped = false;
    let timer = 0;
    let seen = "";
    // One request at a time; the next poll is scheduled after the reply.
    const poll = async () => {
      try {
        const reply = await api.submit({ op: "job-list" });
        if (stopped) return;
        const list: Json[] = reply.result?.jobs ?? [];
        setJobs(list);
        setError(reply.error ?? "");
        const current = list.find((j) => j.job_id === selected);
        if (current && `${current.status}` !== seen) {
          const detail = await api.submit({ op: "job-status", job_id: selected });
          if (stopped) return;
          seen = current.status;
          if (detail.result) onJob(detail.result);
        }
      } catch (e) {
        if (!stopped) setError(String(e));
      }
      if (!stopped) timer = window.setTimeout(poll, 1000);
    };
    poll();
    return () => {
      stopped = true;
      window.clearTimeout(timer);
    };
  }, [selected]);

  return (
    <section className="jobs">
      <header><h2>Jobs</h2><span className="muted">{jobs.length}</span></header>
      {error && <pre className="error" role="alert">{error}</pre>}
      <div className="scroll">
        {jobs.length === 0 && <p className="muted">No jobs yet. Run an operation.</p>}
        {jobs.map((j) => (
          <div key={j.job_id} className={`job ${j.job_id === selected ? "on" : ""}`}>
            <button className="row" onClick={() => onSelect(j.job_id)}>
              <span className={`status ${j.status}`}>{j.status}</span>
              <b>{j.op}</b>
              <span className="muted path">{j.planned_output ?? ""}</span>
              <span className="muted">{Number(j.elapsed_s).toFixed(1)}s</span>
            </button>
            {j.progress && j.status === "running" && <progress value={j.progress.done} max={j.progress.total} />}
            {(j.status === "queued" || j.status === "running") && (
              <button onClick={() => api.submit({ op: "job-cancel", job_id: j.job_id })}>Cancel</button>
            )}
          </div>
        ))}
      </div>
    </section>
  );
}
