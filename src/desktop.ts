import { invoke, isTauri } from "@tauri-apps/api/core";
import type { Commands } from "./commands";

type Resolved = {
  [K in keyof Commands]: {
    args: Commands[K] extends { args: infer A } ? [args: A] : [];
    result: Commands[K]["result"];
  };
};
// 接口把映射结果固化为具体成员，泛型封装（如 changeProjects）才能按约束解析参数。
interface Signatures extends Resolved {}
export type Command = keyof Commands;
export type CommandArgs<K extends Command> = Signatures[K]["args"];
export type CommandResult<K extends Command> = Signatures[K]["result"];
export type CommandWith<Shape> = {
  [K in Command]: Signatures[K] extends Shape ? K : never;
}[Command];

export const desktop = isTauri();
export const call = <K extends Command>(command: K, ...args: CommandArgs<K>) =>
  invoke<CommandResult<K>>(command, ...args);
export const errorText = (error: unknown) =>
  error instanceof Error ? error.message : String(error);

export type Theme = "system" | "light" | "dark";
export type Project = { id: string; name: string; description: string };
export type Projects = { projects: Project[]; activeId: string | null };
export type AppInfo = {
  name: string;
  version: string;
  commit: string;
  builtAt: string;
  dataDir: string;
  logDir: string;
};
export type Mcp = { enabled: boolean; port: number; url: string | null };
export type Update = {
  status: "unconfigured" | "current" | "available";
  version?: string;
  notes?: string;
};
export type License = {
  state:
    | "unconfigured"
    | "unactivated"
    | "valid"
    | "expiring"
    | "expired"
    | "invalid"
    | "recovery";
  message: string;
  configured: boolean;
  expiresAt: string | null;
  warningAt: string | null;
  licenseId: string | null;
};
