#!/usr/bin/env bun

const KINDS = ["opencode", "whelk_daemon"] as const;
type Kind = (typeof KINDS)[number];

interface PairingBlob {
  version: 1;
  name?: string;
  urls: string[];
  token?: string;
  kind?: Kind;
  workspace?: string;
}

function base64url(input: string): string {
  return Buffer.from(input, "utf8")
    .toString("base64")
    .replace(/\+/g, "-")
    .replace(/\//g, "_")
    .replace(/=+$/, "");
}

function parseArgs(argv: string[]): {
  urls: string[];
  token?: string;
  name?: string;
  kind?: Kind;
  workspace?: string;
} {
  const urls: string[] = [];
  let token: string | undefined;
  let name: string | undefined;
  let kind: Kind | undefined;
  let workspace: string | undefined;

  for (let i = 0; i < argv.length; i++) {
    const arg = argv[i];
    if (arg === "--token") {
      token = argv[++i];
    } else if (arg === "--name") {
      name = argv[++i];
    } else if (arg === "--workspace") {
      workspace = argv[++i];
    } else if (arg === "--kind") {
      const value = argv[++i];
      if (!KINDS.includes(value as Kind)) {
        console.error(
          `--kind must be one of ${KINDS.join(", ")}; got '${value}'. A code naming a kind the app does not run is refused when it is scanned.`,
        );
        process.exit(1);
      }
      kind = value as Kind;
    } else {
      urls.push(arg);
    }
  }
  return { urls, token, name, kind, workspace };
}

const { urls, token, name, kind, workspace } = parseArgs(process.argv.slice(2));

if (urls.length === 0) {
  console.error(
    "usage: bun run scripts/make-pairing-blob.ts <url> [<url> …] [--token T] [--name N] [--kind K] [--workspace DIR]",
  );
  process.exit(1);
}

const blob: PairingBlob = { version: 1, urls };
if (name !== undefined) blob.name = name;
if (token !== undefined) blob.token = token;
if (kind !== undefined && kind !== "opencode") blob.kind = kind;
if (workspace !== undefined && workspace.trim() !== "") blob.workspace = workspace.trim();

const json = JSON.stringify(blob);
const encoded = base64url(json);
const link = `whelk://pair?blob=${encoded}`;

console.log("JSON:  " + json);
console.log("blob:  " + encoded);
console.log("URL:   " + link);
