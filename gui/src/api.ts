// The only file that knows how the UI reaches FormFrame.
import { invoke } from "@tauri-apps/api/core";
import { open } from "@tauri-apps/plugin-dialog";

export type Json = Record<string, any>;
export type Reply = { result?: any; error?: string; hint?: string; metrics?: Json };

export const workspace = () => invoke<string>("workspace");
export const index = () => invoke<Json>("discover", { kind: "index" });
export const describe = (op: string) => invoke<Json>("discover", { kind: "describe", name: op });
export const template = (op: string) => invoke<Json>("discover", { kind: "template", name: op });
export const submit = (job: Json) => invoke<Reply>("submit", { job });
export const prepareOutput = (path: string) => invoke<string>("prepare_output", { path });
export const recentOutputs = () => invoke<string[]>("recent_outputs");
export const readOutput = (path: string) => invoke<ArrayBuffer>("read_output", { path });
export const pickFile = async () => {
  const path = await open({ multiple: false, directory: false });
  return typeof path === "string" ? path.replace(/\\/g, "/") : null;
};
