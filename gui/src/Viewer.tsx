import { useEffect, useState } from "react";
import * as api from "./api";
import ModelView from "./ModelView";

export type Shown = { title: string; detail?: unknown; path?: string; error?: string };
const TYPES: Record<string, string> = { png: "image/png", jpg: "image/jpeg", jpeg: "image/jpeg", mp4: "video/mp4" };

type Loaded = { path: string; url?: string; bytes?: ArrayBuffer; text?: string; error?: string };

export default function Viewer({ shown, onOpen }: { shown: Shown; onOpen: (path: string) => void }) {
  const [files, setFiles] = useState<string[]>([]);
  const [loaded, setLoaded] = useState<Loaded | null>(null);
  const refresh = () => api.recentOutputs().then(setFiles).catch(() => setFiles([]));

  useEffect(() => {
    refresh();
    const path = shown.path;
    setLoaded(null);
    if (!path) return;
    let stale = false;
    let url = "";
    const ext = path.split(".").pop()!.toLowerCase();
    api.readOutput(path).then(
      (bytes) => {
        if (stale) return;
        if (ext === "glb") setLoaded({ path, bytes });
        else if (ext === "json") setLoaded({ path, text: new TextDecoder().decode(bytes) });
        else {
          url = URL.createObjectURL(new Blob([bytes], { type: TYPES[ext] }));
          setLoaded({ path, url });
        }
      },
      (e) => !stale && setLoaded({ path, error: String(e) }),
    );
    return () => {
      stale = true;
      if (url) URL.revokeObjectURL(url);
    };
  }, [shown]);

  return (
    <section className="viewer">
      <header>
        <h2>{shown.title}</h2>
        <select aria-label="Recent outputs" value="" onFocus={refresh} onChange={(e) => onOpen(e.target.value)}>
          <option value="">Recent outputs ({files.length})</option>
          {files.map((f) => (
            <option key={f} value={f}>{f.split(/[\\/]/).slice(-3).join("/")}</option>
          ))}
        </select>
        <button onClick={() => api.pickFile().then((p) => p && onOpen(p))}>Open file…</button>
      </header>
      <div className="stage">
        {shown.error && <pre className="error" role="alert">{shown.error}</pre>}
        {!shown.path && !shown.error && <p className="muted">Select a finished job or open a PNG, MP4, GLB or JSON file.</p>}
        {loaded?.error && <pre className="error">{loaded.error}</pre>}
        {loaded?.url && loaded.path.toLowerCase().endsWith(".mp4") && <video src={loaded.url} controls loop />}
        {loaded?.url && !loaded.path.toLowerCase().endsWith(".mp4") && <img src={loaded.url} alt={loaded.path} />}
        {loaded?.bytes && <ModelView bytes={loaded.bytes} />}
        {loaded?.text && <pre>{loaded.text}</pre>}
      </div>
      {shown.path && <p className="muted path">{shown.path}</p>}
      {shown.detail != null && <pre className="detail">{JSON.stringify(shown.detail, null, 2)}</pre>}
    </section>
  );
}
