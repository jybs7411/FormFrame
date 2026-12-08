import { useEffect, useMemo, useState } from "react";
import Form from "@rjsf/core";
import type { RJSFSchema } from "@rjsf/utils";
import { customizeValidator } from "@rjsf/validator-ajv8";
import Ajv2020 from "ajv/dist/2020";
import * as api from "./api";
import Guard from "./Guard";
import { completeDefs } from "./schema";
import type { Json, Reply } from "./api";

const validator = customizeValidator({ AjvClass: Ajv2020 });
// Set by the Run / Dry run buttons, not by the user.
const MANAGED = ["op", "async", "dry_run"];
const FILE_FIELDS = ["model", "video", "audio", "reference", "high", "low", "tracks"];

const clean = (data: Json) =>
  Object.fromEntries(Object.entries(data).filter(([, v]) => v !== undefined && v !== ""));

type Props = { op: string; onQueued: (id: string) => void; onReply: (title: string, reply: Reply) => void };

export default function Inspector({ op, onQueued, onReply }: Props) {
  const [spec, setSpec] = useState<Json | null>(null);
  const [data, setData] = useState<Json>({});
  const [text, setText] = useState("{}");
  const [mode, setMode] = useState<"form" | "json">("form");
  const [error, setError] = useState("");
  const [busy, setBusy] = useState(false);

  const update = (next: Json) => {
    setData(next);
    setText(JSON.stringify(next, null, 2));
  };

  useEffect(() => {
    let stale = false;
    Promise.all([api.describe(op), api.template(op).catch(() => ({}))])
      .then(([described, example]) => {
        if (stale) return;
        const { op: _, ...rest } = example as Json;
        setSpec(described);
        update(rest.error ? {} : rest);
      })
      .catch((e) => !stale && setError(String(e)));
    return () => {
      stale = true;
    };
  }, [op]);

  const properties: Json = spec?.schema?.properties ?? {};
  const required: string[] = (spec?.schema?.required ?? []).filter((k: string) => !MANAGED.includes(k));
  const shown = Object.keys(properties).filter(
    (k) => !MANAGED.includes(k) && (required.includes(k) || k in data),
  );
  const available = Object.keys(properties).filter((k) => !MANAGED.includes(k) && !shown.includes(k));
  const shownKey = shown.join(",");

  // Only the fields in use are rendered: `shot` alone has well over fifty.
  const schema = useMemo<RJSFSchema>(
    () => ({
      type: "object",
      properties: Object.fromEntries(shown.map((k) => [k, properties[k]])),
      required,
      $defs: completeDefs(properties, spec?.$defs ?? {}),
    }),
    [spec, shownKey],
  );

  async function run(dry: boolean) {
    setError("");
    setBusy(true);
    try {
      const input: Json = mode === "json" ? JSON.parse(text) : data;
      const job: Json = { ...clean(input), op };
      const control = op.startsWith("job-");
      if (dry) job.dry_run = true;
      else if (!control) {
        job.async = true;
        if (typeof job.output === "string") job.output = await api.prepareOutput(job.output);
        const { op: _, async: __, ...kept } = job;
        update(kept);
      }
      const reply = await api.submit(job);
      if (reply.error) setError([reply.error, reply.hint].filter(Boolean).join("\n"));
      else if (job.async && reply.result?.job_id) onQueued(reply.result.job_id);
      else onReply(dry ? `${op} dry run` : op, reply);
    } catch (e) {
      setError(String(e));
    } finally {
      setBusy(false);
    }
  }

  function switchMode(next: "form" | "json") {
    if (next === "form" && mode === "json") {
      try {
        update(JSON.parse(text));
      } catch (e) {
        setError(`Fix the JSON first: ${e}`);
        return;
      }
    }
    setError("");
    setMode(next);
  }

  async function browse(field: string) {
    const path = await api.pickFile();
    if (path) update({ ...data, [field]: path });
  }

  if (!spec) return <section className="inspector">{error || "Loading…"}</section>;

  return (
    <section className="inspector">
      <header>
        <h2>{op}</h2>
        <span className="muted">{spec.domain}</span>
        <div className="tabs">
          <button className={mode === "form" ? "on" : ""} onClick={() => switchMode("form")}>Form</button>
          <button className={mode === "json" ? "on" : ""} onClick={() => switchMode("json")}>JSON</button>
        </div>
      </header>

      <div className="scroll">
        {mode === "json" ? (
          <textarea aria-label="Job JSON" spellCheck={false} value={text} onChange={(e) => setText(e.target.value)} />
        ) : (
          <>
            {available.length > 0 && (
              <select
                aria-label="Add field"
                value=""
                onChange={(e) => {
                  const key = e.target.value;
                  const type = properties[key]?.type;
                  const blank = type === "array" ? [] : type === "object" ? {} : type === "boolean" ? false : "";
                  update({ ...data, [key]: properties[key]?.default ?? blank });
                }}
              >
                <option value="">Add field… ({available.length} more)</option>
                {available.map((k) => <option key={k}>{k}</option>)}
              </select>
            )}
            <div className="chips">
              {shown.filter((k) => !required.includes(k)).map((k) => (
                <button
                  key={k}
                  title={`Remove ${k}`}
                  onClick={() => {
                    const { [k]: _, ...rest } = data;
                    update(rest);
                  }}
                >
                  {k} ×
                </button>
              ))}
              {shown.filter((k) => FILE_FIELDS.includes(k)).map((k) => (
                <button key={`file-${k}`} className="browse" onClick={() => browse(k)}>Browse {k}…</button>
              ))}
            </div>
            <Guard key={`${op}:${shownKey}`}>
            <Form
              key={`${op}:${shownKey}`}
              tagName="div"
              schema={schema}
              formData={data}
              validator={validator}
              onChange={(e) => update({ ...data, ...e.formData })}
            >
              <></>
            </Form>
            </Guard>
          </>
        )}
      </div>

      {error && <pre className="error" role="alert">{error}</pre>}
      <footer>
        <button className="primary" disabled={busy} onClick={() => run(false)}>Run</button>
        <button disabled={busy} onClick={() => run(true)}>Dry run</button>
      </footer>
    </section>
  );
}
