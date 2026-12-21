// Lightweight Cloudflare Worker + Durable Object pairing & directory service.
// Stores zero chats and zero raw secrets — only environment metadata, pairing
// links, auth hashes, and optional APNs device tokens.

const PAIR_TTL_SECONDS = 300; // 5 minutes
const ONLINE_STALE_SECONDS = 90;
const MAX_CLOCK_SKEW_SECONDS = 300; // +/- 5 minutes
const PAIR_CODE_LENGTH = 6;
// 32 unambiguous uppercase alphanumeric characters (excludes 0, O, 1, I).
const PAIR_ALPHABET = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";

const encoder = new TextEncoder();

const CORS_HEADERS = {
  "access-control-allow-origin": "*",
  "access-control-allow-methods": "GET, POST, OPTIONS",
  "access-control-allow-headers":
    "content-type, x-gucci-env, x-gucci-ts, x-gucci-nonce, x-gucci-sig",
};

function jsonResponse(data, status = 200) {
  return new Response(JSON.stringify(data), {
    status,
    headers: {
      "content-type": "application/json; charset=utf-8",
      ...CORS_HEADERS,
    },
  });
}

function errorResponse(message, status = 400) {
  return jsonResponse({ error: message }, status);
}

/**
 * Generates a 6-character uppercase alphanumeric pairing code without ambiguous
 * characters (0/O/1/I). Alphabet length is 32 so byte & 31 has zero modulo bias.
 */
export function generatePairCode() {
  const bytes = new Uint8Array(PAIR_CODE_LENGTH);
  crypto.getRandomValues(bytes);
  let code = "";
  for (let i = 0; i < PAIR_CODE_LENGTH; i++) {
    code += PAIR_ALPHABET[bytes[i] & 31];
  }
  return code;
}

export function normalizePairCode(code) {
  if (typeof code !== "string") return "";
  return code.trim().replace(/[-\s]/g, "").toUpperCase();
}

function toHex(bytes) {
  let out = "";
  for (let i = 0; i < bytes.length; i++) {
    out += bytes[i].toString(16).padStart(2, "0");
  }
  return out;
}

function decodeHex(str) {
  if (str.length % 2 !== 0 || !/^[0-9a-fA-F]+$/.test(str)) return null;
  const out = new Uint8Array(str.length / 2);
  for (let i = 0; i < out.length; i++) {
    out[i] = parseInt(str.slice(i * 2, i * 2 + 2), 16);
  }
  return out;
}

function decodeBase64(str) {
  try {
    const normalized = str.replace(/-/g, "+").replace(/_/g, "/");
    const padded = normalized + "=".repeat((4 - (normalized.length % 4)) % 4);
    const bin = atob(padded);
    const out = new Uint8Array(bin.length);
    for (let i = 0; i < bin.length; i++) {
      out[i] = bin.charCodeAt(i);
    }
    return out;
  } catch {
    return null;
  }
}

function decodeSignature(sig) {
  if (typeof sig !== "string" || sig.length === 0) return null;
  const trimmed = sig.trim();
  if (trimmed.length === 64) {
    const hexBytes = decodeHex(trimmed);
    if (hexBytes) return hexBytes;
  }
  const b64Bytes = decodeBase64(trimmed);
  if (b64Bytes && b64Bytes.length === 32) return b64Bytes;
  return null;
}

function timingSafeEqualBytes(a, b) {
  if (!a || !b || a.length !== b.length) return false;
  let diff = 0;
  for (let i = 0; i < a.length; i++) {
    diff |= a[i] ^ b[i];
  }
  return diff === 0;
}

async function sha256Hex(bytes) {
  const digest = await crypto.subtle.digest("SHA-256", bytes);
  return toHex(new Uint8Array(digest));
}

async function hmacSha256(secret, message) {
  const key = await crypto.subtle.importKey(
    "raw",
    encoder.encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
  const sig = await crypto.subtle.sign("HMAC", key, encoder.encode(message));
  return new Uint8Array(sig);
}

/**
 * Computes an HMAC-SHA256 hex signature for a request.
 * Canonical payload: "{METHOD}\n{path}\n{ts}\n{nonce}\n{body_sha256_hex}"
 */
export async function signRequest({
  method,
  path,
  ts,
  nonce = "",
  body = "",
  secretHash,
}) {
  const bodyBytes =
    typeof body === "string"
      ? encoder.encode(body)
      : body instanceof Uint8Array
        ? body
        : new Uint8Array(0);
  const bodyHash = await sha256Hex(bodyBytes);
  const canonical = `${method.toUpperCase()}\n${path}\n${ts}\n${nonce}\n${bodyHash}`;
  const sigBytes = await hmacSha256(secretHash, canonical);
  return toHex(sigBytes);
}

function isNonEmptyString(val) {
  return typeof val === "string" && val.trim().length > 0;
}

function sanitizeRunners(runners) {
  if (runners === undefined || runners === null) return [];
  if (!Array.isArray(runners)) return null;
  const out = [];
  for (const r of runners) {
    if (typeof r !== "string") return null;
    out.push(r);
  }
  return out;
}

function formatPeer(row, nowSec) {
  let runners = [];
  try {
    const parsed = JSON.parse(row.runners_json);
    if (Array.isArray(parsed)) runners = parsed;
  } catch {
    runners = [];
  }
  const lastSeen = Number(row.last_seen);
  return {
    environmentId: row.environment_id,
    name: row.name,
    tunnelUrl: row.tunnel_url,
    runners,
    online: nowSec - lastSeen <= ONLINE_STALE_SECONDS,
    lastSeen,
  };
}

export class DirectoryDO {
  constructor(ctx, env) {
    this.ctx = ctx;
    this.env = env;
    this.sql = ctx.storage.sql;
    this.now = typeof env?.__NOW === "function" ? env.__NOW : () => Date.now();
    this.#initSchema();
  }

  #nowSec() {
    return Math.floor(this.now() / 1000);
  }

  #initSchema() {
    this.sql.exec(`
      CREATE TABLE IF NOT EXISTS environments (
        environment_id TEXT PRIMARY KEY,
        name TEXT NOT NULL,
        tunnel_url TEXT NOT NULL,
        secret_hash TEXT NOT NULL,
        runners_json TEXT NOT NULL DEFAULT '[]',
        last_seen INTEGER NOT NULL,
        created_at INTEGER NOT NULL
      )
    `);
    this.sql.exec(`
      CREATE TABLE IF NOT EXISTS pair_codes (
        code TEXT PRIMARY KEY,
        creator_env_id TEXT NOT NULL,
        tunnel_secret TEXT,
        expires_at INTEGER NOT NULL,
        created_at INTEGER NOT NULL
      )
    `);
    try {
      this.sql.exec("ALTER TABLE pair_codes ADD COLUMN tunnel_secret TEXT");
    } catch {
      // Column already exists.
    }
    this.sql.exec(`
      CREATE TABLE IF NOT EXISTS pairings (
        env_a TEXT NOT NULL,
        env_b TEXT NOT NULL,
        created_at INTEGER NOT NULL,
        PRIMARY KEY (env_a, env_b)
      )
    `);
    this.sql.exec(`
      CREATE TABLE IF NOT EXISTS push_tokens (
        environment_id TEXT NOT NULL,
        device_token TEXT NOT NULL,
        platform TEXT NOT NULL DEFAULT 'ios',
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        PRIMARY KEY (environment_id, device_token)
      )
    `);
  }

  #getEnvironment(environmentId) {
    const rows = this.sql
      .exec(
        "SELECT environment_id, name, tunnel_url, secret_hash, runners_json, last_seen, created_at FROM environments WHERE environment_id = ?",
        environmentId,
      )
      .toArray();
    return rows.length > 0 ? rows[0] : null;
  }

  #upsertEnvironment({ environmentId, name, tunnelUrl, secretHash, runners, nowSec }) {
    this.sql.exec(
      `INSERT INTO environments (environment_id, name, tunnel_url, secret_hash, runners_json, last_seen, created_at)
       VALUES (?, ?, ?, ?, ?, ?, ?)
       ON CONFLICT(environment_id) DO UPDATE SET
         name = excluded.name,
         tunnel_url = excluded.tunnel_url,
         secret_hash = excluded.secret_hash,
         runners_json = excluded.runners_json,
         last_seen = excluded.last_seen`,
      environmentId,
      name,
      tunnelUrl,
      secretHash,
      JSON.stringify(runners),
      nowSec,
      nowSec,
    );
  }

  #listPeers(environmentId, nowSec) {
    const rows = this.sql
      .exec(
        `SELECT e.environment_id, e.name, e.tunnel_url, e.runners_json, e.last_seen
         FROM pairings p
         JOIN environments e ON e.environment_id = p.env_b
         WHERE p.env_a = ?
         ORDER BY e.name ASC, e.environment_id ASC`,
        environmentId,
      )
      .toArray();
    return rows.map((row) => formatPeer(row, nowSec));
  }

  #arePaired(envA, envB) {
    const rows = this.sql
      .exec("SELECT 1 AS ok FROM pairings WHERE env_a = ? AND env_b = ?", envA, envB)
      .toArray();
    return rows.length > 0;
  }

  async #authenticate(request, url, rawBodyBytes) {
    const envId = request.headers.get("x-gucci-env")?.trim();
    const tsHeader = request.headers.get("x-gucci-ts")?.trim();
    const sigHeader = request.headers.get("x-gucci-sig")?.trim();
    const nonce = request.headers.get("x-gucci-nonce") ?? "";

    if (!envId || !tsHeader || !sigHeader) {
      return { ok: false, response: errorResponse("Missing authentication headers", 401) };
    }

    if (!/^-?\d+$/.test(tsHeader)) {
      return { ok: false, response: errorResponse("Invalid timestamp header", 401) };
    }
    const ts = Number.parseInt(tsHeader, 10);
    const nowSec = this.#nowSec();
    if (Math.abs(nowSec - ts) > MAX_CLOCK_SKEW_SECONDS) {
      return { ok: false, response: errorResponse("Request timestamp expired", 401) };
    }

    const envRow = this.#getEnvironment(envId);
    if (!envRow) {
      return { ok: false, response: errorResponse("Unknown environment", 401) };
    }

    const providedSig = decodeSignature(sigHeader);
    if (!providedSig) {
      return { ok: false, response: errorResponse("Invalid signature format", 401) };
    }

    const bodyHash = await sha256Hex(rawBodyBytes);
    const method = request.method.toUpperCase();
    const canonicalPath = `${method}\n${url.pathname}\n${tsHeader}\n${nonce}\n${bodyHash}`;
    const expectedPathSig = await hmacSha256(envRow.secret_hash, canonicalPath);

    let valid = timingSafeEqualBytes(providedSig, expectedPathSig);
    if (!valid && url.search) {
      const canonicalFull = `${method}\n${url.pathname}${url.search}\n${tsHeader}\n${nonce}\n${bodyHash}`;
      const expectedFullSig = await hmacSha256(envRow.secret_hash, canonicalFull);
      valid = timingSafeEqualBytes(providedSig, expectedFullSig);
    }

    if (!valid) {
      return { ok: false, response: errorResponse("Invalid signature", 401) };
    }

    return { ok: true, envId, envRow, nowSec };
  }

  async #parseJsonBody(request) {
    const rawBuffer = await request.arrayBuffer();
    const rawBytes = new Uint8Array(rawBuffer);
    if (rawBytes.length === 0) {
      return { ok: true, rawBytes, body: {} };
    }
    try {
      const text = new TextDecoder().decode(rawBytes);
      const body = JSON.parse(text);
      if (body === null || typeof body !== "object" || Array.isArray(body)) {
        return { ok: false, response: errorResponse("JSON body must be an object", 400) };
      }
      return { ok: true, rawBytes, body };
    } catch {
      return { ok: false, response: errorResponse("Invalid JSON body", 400) };
    }
  }

  async #handlePairCreate(request) {
    const parsed = await this.#parseJsonBody(request);
    if (!parsed.ok) return parsed.response;

    const { environmentId, name, tunnelUrl, secretHash, secret, runners } = parsed.body;
    const cleanRunners = sanitizeRunners(runners);
    if (
      !isNonEmptyString(environmentId) ||
      !isNonEmptyString(name) ||
      typeof tunnelUrl !== "string" ||
      !isNonEmptyString(secretHash) ||
      cleanRunners === null
    ) {
      return errorResponse(
        "Required fields: environmentId, name, tunnelUrl, secretHash, runners[]",
        400,
      );
    }

    const nowSec = this.#nowSec();
    this.#upsertEnvironment({
      environmentId: environmentId.trim(),
      name: name.trim(),
      tunnelUrl: tunnelUrl.trim(),
      secretHash: secretHash.trim(),
      runners: cleanRunners,
      nowSec,
    });

    // Prune expired pairing codes.
    this.sql.exec("DELETE FROM pair_codes WHERE expires_at <= ?", nowSec);

    const expiresAt = nowSec + PAIR_TTL_SECONDS;
    let code = "";
    for (let attempt = 0; attempt < 5; attempt++) {
      const candidate = generatePairCode();
      const existing = this.sql
        .exec("SELECT code FROM pair_codes WHERE code = ?", candidate)
        .toArray();
      if (existing.length === 0) {
        code = candidate;
        break;
      }
    }
    if (!code) {
      return errorResponse("Failed to allocate pairing code", 500);
    }

    const tunnelSecret = isNonEmptyString(secret) ? secret.trim() : null;
    this.sql.exec(
      "INSERT INTO pair_codes (code, creator_env_id, tunnel_secret, expires_at, created_at) VALUES (?, ?, ?, ?, ?)",
      code,
      environmentId.trim(),
      tunnelSecret,
      expiresAt,
      nowSec,
    );

    return jsonResponse({ code, expiresAt }, 200);
  }

  async #handlePairClaim(request) {
    const parsed = await this.#parseJsonBody(request);
    if (!parsed.ok) return parsed.response;

    const { code, environmentId, name, tunnelUrl, secretHash, runners } = parsed.body;
    const normalizedCode = normalizePairCode(code);
    const cleanRunners = sanitizeRunners(runners);
    if (
      !normalizedCode ||
      !isNonEmptyString(environmentId) ||
      !isNonEmptyString(name) ||
      typeof tunnelUrl !== "string" ||
      !isNonEmptyString(secretHash) ||
      cleanRunners === null
    ) {
      return errorResponse(
        "Required fields: code, environmentId, name, tunnelUrl, secretHash, runners[]",
        400,
      );
    }

    const nowSec = this.#nowSec();
    const rows = this.sql
      .exec(
        "SELECT code, creator_env_id, tunnel_secret, expires_at FROM pair_codes WHERE code = ?",
        normalizedCode,
      )
      .toArray();

    if (rows.length === 0) {
      return errorResponse("Pairing code not found", 404);
    }

    const pairRow = rows[0];
    // Atomically consume the code (one-time use) before any further work.
    this.sql.exec("DELETE FROM pair_codes WHERE code = ?", normalizedCode);

    if (Number(pairRow.expires_at) <= nowSec) {
      return errorResponse("Pairing code expired", 410);
    }

    const claimerId = environmentId.trim();
    const creatorId = pairRow.creator_env_id;
    if (claimerId === creatorId) {
      return errorResponse("Cannot pair an environment with itself", 400);
    }

    const creatorRow = this.#getEnvironment(creatorId);
    if (!creatorRow) {
      return errorResponse("Pairing creator environment no longer exists", 404);
    }

    this.#upsertEnvironment({
      environmentId: claimerId,
      name: name.trim(),
      tunnelUrl: tunnelUrl.trim(),
      secretHash: secretHash.trim(),
      runners: cleanRunners,
      nowSec,
    });

    this.sql.exec(
      "INSERT OR REPLACE INTO pairings (env_a, env_b, created_at) VALUES (?, ?, ?)",
      creatorId,
      claimerId,
      nowSec,
    );
    this.sql.exec(
      "INSERT OR REPLACE INTO pairings (env_a, env_b, created_at) VALUES (?, ?, ?)",
      claimerId,
      creatorId,
      nowSec,
    );

    const peer = formatPeer(creatorRow, nowSec);
    if (pairRow.tunnel_secret) {
      peer.secret = pairRow.tunnel_secret;
    }
    return jsonResponse({ peer }, 200);
  }

  async #handleHeartbeat(request, url) {
    const parsed = await this.#parseJsonBody(request);
    if (!parsed.ok) return parsed.response;

    const auth = await this.#authenticate(request, url, parsed.rawBytes);
    if (!auth.ok) return auth.response;

    const { environmentId, tunnelUrl, runners, name } = parsed.body;
    if (environmentId !== undefined && environmentId !== auth.envId) {
      return errorResponse("Environment ID mismatch", 403);
    }

    const nextUrl = isNonEmptyString(tunnelUrl) ? tunnelUrl.trim() : auth.envRow.tunnel_url;
    const nextName = isNonEmptyString(name) ? name.trim() : auth.envRow.name;
    let nextRunnersJson = auth.envRow.runners_json;
    if (runners !== undefined) {
      const cleanRunners = sanitizeRunners(runners);
      if (cleanRunners === null) {
        return errorResponse("runners must be an array of strings", 400);
      }
      nextRunnersJson = JSON.stringify(cleanRunners);
    }

    this.sql.exec(
      `UPDATE environments
       SET name = ?, tunnel_url = ?, runners_json = ?, last_seen = ?
       WHERE environment_id = ?`,
      nextName,
      nextUrl,
      nextRunnersJson,
      auth.nowSec,
      auth.envId,
    );

    const peers = this.#listPeers(auth.envId, auth.nowSec);
    return jsonResponse({ ok: true, peers }, 200);
  }

  async #handleEnvList(request, url) {
    const auth = await this.#authenticate(request, url, new Uint8Array(0));
    if (!auth.ok) return auth.response;

    const queryEnvId = url.searchParams.get("environmentId")?.trim();
    if (queryEnvId && queryEnvId !== auth.envId) {
      return errorResponse("Environment ID mismatch", 403);
    }

    const peers = this.#listPeers(auth.envId, auth.nowSec);
    return jsonResponse({ peers }, 200);
  }

  async #handleUnlink(request, url) {
    const parsed = await this.#parseJsonBody(request);
    if (!parsed.ok) return parsed.response;

    const auth = await this.#authenticate(request, url, parsed.rawBytes);
    if (!auth.ok) return auth.response;

    const { environmentId, peerEnvironmentId, peerId } = parsed.body;
    if (environmentId !== undefined && environmentId !== auth.envId) {
      return errorResponse("Environment ID mismatch", 403);
    }

    const targetPeer = peerEnvironmentId ?? peerId;
    if (!isNonEmptyString(targetPeer)) {
      return errorResponse("Required field: peerEnvironmentId", 400);
    }

    const targetId = targetPeer.trim();
    const existed = this.#arePaired(auth.envId, targetId);
    this.sql.exec(
      "DELETE FROM pairings WHERE (env_a = ? AND env_b = ?) OR (env_a = ? AND env_b = ?)",
      auth.envId,
      targetId,
      targetId,
      auth.envId,
    );

    return jsonResponse({ ok: true, unlinked: existed }, 200);
  }

  async #handlePushRegister(request, url) {
    const parsed = await this.#parseJsonBody(request);
    if (!parsed.ok) return parsed.response;

    const auth = await this.#authenticate(request, url, parsed.rawBytes);
    if (!auth.ok) return auth.response;

    const { environmentId, deviceToken, platform = "ios" } = parsed.body;
    if (environmentId !== undefined && environmentId !== auth.envId) {
      return errorResponse("Environment ID mismatch", 403);
    }
    if (!isNonEmptyString(deviceToken)) {
      return errorResponse("Required field: deviceToken", 400);
    }
    const cleanPlatform = isNonEmptyString(platform) ? platform.trim() : "ios";

    this.sql.exec(
      `INSERT INTO push_tokens (environment_id, device_token, platform, created_at, updated_at)
       VALUES (?, ?, ?, ?, ?)
       ON CONFLICT(environment_id, device_token) DO UPDATE SET
         platform = excluded.platform,
         updated_at = excluded.updated_at`,
      auth.envId,
      deviceToken.trim(),
      cleanPlatform,
      auth.nowSec,
      auth.nowSec,
    );

    const countRow = this.sql
      .exec(
        "SELECT COUNT(*) AS count FROM push_tokens WHERE environment_id = ?",
        auth.envId,
      )
      .toArray()[0];

    return jsonResponse({ ok: true, registered: Number(countRow?.count ?? 0) }, 200);
  }

  async #handlePushNotify(request, url) {
    const parsed = await this.#parseJsonBody(request);
    if (!parsed.ok) return parsed.response;

    const auth = await this.#authenticate(request, url, parsed.rawBytes);
    if (!auth.ok) return auth.response;

    const { environmentId, targetEnvironmentId } = parsed.body;
    if (environmentId !== undefined && environmentId !== auth.envId) {
      return errorResponse("Environment ID mismatch", 403);
    }

    const targetId = isNonEmptyString(targetEnvironmentId)
      ? targetEnvironmentId.trim()
      : auth.envId;

    if (targetId !== auth.envId && !this.#arePaired(auth.envId, targetId)) {
      return errorResponse("Target environment is not paired", 403);
    }

    const tokens = this.sql
      .exec(
        "SELECT device_token, platform FROM push_tokens WHERE environment_id = ?",
        targetId,
      )
      .toArray();

    // APNs dispatch will plug in here once Apple credentials are configured.
    return jsonResponse({ ok: true, queued: tokens.length }, 200);
  }

  async fetch(request) {
    if (request.method === "OPTIONS") {
      return new Response(null, { status: 204, headers: CORS_HEADERS });
    }

    const url = new URL(request.url);
    const { pathname } = url;

    if (request.method === "GET" && pathname === "/health") {
      return jsonResponse({ ok: true }, 200);
    }
    if (request.method === "POST" && pathname === "/pair/create") {
      return this.#handlePairCreate(request);
    }
    if (request.method === "POST" && pathname === "/pair/claim") {
      return this.#handlePairClaim(request);
    }
    if (request.method === "POST" && pathname === "/env/heartbeat") {
      return this.#handleHeartbeat(request, url);
    }
    if (request.method === "GET" && pathname === "/env/list") {
      return this.#handleEnvList(request, url);
    }
    if (request.method === "POST" && pathname === "/env/unlink") {
      return this.#handleUnlink(request, url);
    }
    if (request.method === "POST" && pathname === "/push/register") {
      return this.#handlePushRegister(request, url);
    }
    if (request.method === "POST" && pathname === "/push/notify") {
      return this.#handlePushNotify(request, url);
    }

    return errorResponse("Not found", 404);
  }
}

export default {
  async fetch(request, env) {
    if (request.method === "OPTIONS") {
      return new Response(null, { status: 204, headers: CORS_HEADERS });
    }

    const url = new URL(request.url);
    if (request.method === "GET" && url.pathname === "/health") {
      return jsonResponse({ ok: true }, 200);
    }

    const id = env.DIRECTORY.idFromName("global");
    const stub = env.DIRECTORY.get(id);
    return stub.fetch(request);
  },
};
