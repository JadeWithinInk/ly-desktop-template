import type { KeyObject } from "node:crypto";

export type Git = (...args: string[]) => string;
export type PublicKey = { id: Buffer; label: string; key: KeyObject };
export type Endpoints = { stable: string; beta?: string };
export type Manifest = {
  version: string;
  notes?: string;
  pub_date?: string;
  platforms: Record<string, { signature: string; url: string }>;
  rollback_from?: string[];
};
export type Change = { sha: string; pr: number | null; title: string };
export type Group = { label: string; items: string[] };

export const guide: string;
export const BETA_TAG: string;
export const PLATFORM: string;
export const BREAKING: string;
export const FIXES: string;
export const CHANGES: string;
export const APP_NOTES_ITEMS: number;
export const APP_NOTES_LENGTH: number;
export const CHANGELOG_HEADER: string;

export function fail(message: string): never;
export function parseVersion(
  text: string,
): { core: number[]; pre: string[] } | null;
export function compareVersions(a: string, b: string): number;
export function isPrerelease(text: string): boolean;
export function parsePublicKey(base64: string, source: string): PublicKey;
export function verifySignature(
  data: Buffer,
  signature: string,
  publicKey: PublicKey,
  file: string,
): string;
export function githubEndpoints(repo: string): Required<Endpoints>;
export function updaterConfig(text: string): {
  endpoints: Endpoints;
  publicKey: string;
  key: PublicKey;
};
export function rehearsalConfig(
  publicKey: string,
  repo: string,
): { enabled: true; publicKey: string; endpoints: Required<Endpoints> };
export function buildManifest(input: {
  version: string;
  notes: string;
  signature: string;
  url: string;
  pubDate: Date;
}): Manifest;
export function checkManifest(manifest: unknown, what: string): Manifest;
export function pickChannel(
  current: unknown,
  next: unknown,
): { manifest: Manifest; changed: boolean };
export function rollbackManifest(
  good: unknown,
  from: string[],
  notes?: string,
): Manifest & { rollback_from: string[] };
export function gitRunner(cwd: string): Git;
export function refExists(git: Git, ref: string): boolean;
export function tagMessage(git: Git, tag: string): string;
export function previousTag(
  git: Git,
  current: string,
  to: string,
): string | null;
export function collectChanges(
  git: Git,
  from: string | null,
  to: string,
): Change[];
export function fetchPullTitles(
  repo: string,
  numbers: number[],
  options: { token?: string; fetch: typeof fetch },
): Promise<Map<number, string>>;
export function groupChanges(entries: Change[]): Group[];
export function renderGroups(groups: Group[]): string;
export function parseGroups(markdown: string): Group[];
export function renderAppNotes(groups: Group[]): string;
export function changelogSection(text: string, version: string): string | null;
export function updateChangelog(
  text: string,
  version: string,
  date: string,
  body: string,
): string;
export function releaseNotes(input: {
  summary: string;
  groups: Group[];
  repo: string | null;
  from: string | null;
  tag: string;
  fallback: string;
}): { body: string; app: string };
