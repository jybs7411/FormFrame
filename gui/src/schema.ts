import type { Json } from "./api";

const NUMBERS3 = { type: "array", items: { type: "number" }, minItems: 3, maxItems: 3 };
// job.schema.json refers to `vec3` without defining it; a missing ref would crash the form.
const FALLBACKS: Json = { vec3: NUMBERS3 };

export function completeDefs(root: Json, defs: Json): Json {
  const out = { ...defs };
  const walk = (node: unknown) => {
    if (!node || typeof node !== "object") return;
    const ref = (node as Json).$ref;
    if (typeof ref === "string" && ref.startsWith("#/$defs/")) {
      const name = ref.slice("#/$defs/".length);
      out[name] ??= FALLBACKS[name] ?? {};
    }
    Object.values(node).forEach(walk);
  };
  walk(root);
  walk(defs);
  return out;
}
