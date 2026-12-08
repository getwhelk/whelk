#!/usr/bin/env bun

import { createSign } from "node:crypto";
import { readFileSync } from "node:fs";

const VERSION = 1;
const PREFIX = "whelk-teams";

type Tier = "teams" | "enterprise";

interface Claims {
  version: number;
  team: string;
  team_id?: string;
  tier?: Tier;
  seats: number;
  seat: number;
  issued_at: number;
  expires_at: number;
}

function flag(name: string): string | undefined {
  const i = process.argv.indexOf(`--${name}`);
  return i >= 0 ? process.argv[i + 1] : undefined;
}

function die(message: string): never {
  console.error(`error: ${message}`);
  console.error(
    "usage: issue-license.ts (WHELK_LICENSE_KEY=... | --key <path>) --team <name> --seats <n> [--months <n>] [--tier teams|enterprise] [--team-id <id>] [--out fixture]",
  );
  process.exit(1);
}

function base64url(bytes: Uint8Array | Buffer): string {
  return Buffer.from(bytes)
    .toString("base64")
    .replace(/\+/g, "-")
    .replace(/\//g, "_")
    .replace(/=+$/, "");
}

function issue(privateKeyPem: string, claims: Claims): string {
  const payload = base64url(Buffer.from(JSON.stringify(claims), "utf8"));
  const signature = createSign("sha256")
    .update(payload, "utf8")
    .sign(privateKeyPem);
  return `${PREFIX}.${VERSION}.${payload}.${base64url(signature)}`;
}

const keyEnv = process.env.WHELK_LICENSE_KEY;
const keyPath = flag("key");
if (keyEnv && keyPath)
  die("both WHELK_LICENSE_KEY and --key are set; pass one so it is clear which key signed");
if (!keyEnv && !keyPath)
  die("set WHELK_LICENSE_KEY, or pass --key <path> to read one from a file");
const team = flag("team") ?? die("--team is required");
const seats = Number(flag("seats"));
if (!Number.isInteger(seats) || seats < 1)
  die("--seats must be a whole number, 1 or more");
const months = flag("months") === undefined ? 12 : Number(flag("months"));
if (!Number.isFinite(months)) die("--months must be a number");
const tier = (flag("tier") ?? "teams") as Tier;
if (tier !== "teams" && tier !== "enterprise")
  die("--tier must be teams or enterprise");
const teamId = flag("team-id");

let privateKeyPem: string;
if (keyEnv) {
  privateKeyPem = keyEnv.includes("\\n") ? keyEnv.replace(/\\n/g, "\n") : keyEnv;
} else {
  try {
    privateKeyPem = readFileSync(
      keyPath!.replace(/^~/, process.env.HOME ?? "~"),
      "utf8",
    );
  } catch {
    die(`cannot read the signing key at ${keyPath}`);
  }
}
if (!privateKeyPem.includes("PRIVATE KEY"))
  die("that does not look like a PEM private key; check the value, not the format of the token");

const expiry = new Date();
expiry.setMonth(expiry.getMonth() + months);
const expiresAt = Math.floor(expiry.getTime() / 1000);

const issuedAt =
  months > 0
    ? Math.floor(Date.now() / 1000)
    : (() => {
        const issue = new Date(expiry);
        issue.setMonth(issue.getMonth() - 12);
        return Math.floor(issue.getTime() / 1000);
      })();

if (expiresAt <= Math.floor(Date.now() / 1000)) {
  console.error(
    `note: this license is already expired (${new Date(expiresAt * 1000).toISOString()}),`,
  );
  console.error(
    `      issued ${new Date(issuedAt * 1000).toISOString()}, so it reads as one that was`,
  );
  console.error(
    "      sold and lapsed. That is what a negative --months is for.",
  );
}

const fixture = flag("out") === "fixture";
if (!fixture) {
  console.error(
    `# ${team}: ${seats} seat(s), expiring ${new Date(expiresAt * 1000).toISOString()}`,
  );
}

for (let seat = 1; seat <= seats; seat++) {
  const token = issue(privateKeyPem, {
    version: VERSION,
    team,
    ...(teamId ? { team_id: teamId } : {}),
    ...(tier === "enterprise" ? { tier } : {}),
    seats,
    seat,
    issued_at: issuedAt,
    expires_at: expiresAt,
  });
  if (fixture) {
    console.log(
      `# One real license, signed by the real key, deliberately expired.`,
    );
    console.log(
      `# It proves the whole path end to end: only the private key can`,
    );
    console.log(
      `# produce this, and no test can fake it. Expired, so possessing it`,
    );
    console.log(`# grants nothing to anyone who clones this repository.`);
    console.log(`expired_token=${token}`);
    console.log(`expired_team=${team}`);
    console.log(`expired_expires_at=${expiresAt}`);
  } else {
    console.log(`seat ${seat}/${seats}: ${token}`);
  }
}
