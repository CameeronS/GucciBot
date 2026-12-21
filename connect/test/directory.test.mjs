import { describe, it } from "node:test";
import assert from "node:assert/strict";
import { DatabaseSync } from "node:sqlite";
import worker, { DirectoryDO, signRequest } from "../src/index.mjs";

/**
 * Minimal Cloudflare Durable Object SQLite shim backed by Node's built-in
 * `node:sqlite` DatabaseSync so DirectoryDO runs real SQL in tests.
 */
function createTestHarness(initialTimeMs = 1_750_000_000_000) {
  let currentTimeMs = initialTimeMs;
  const db = new DatabaseSync(":memory:");

  const sql = {
    exec(query, ...bindings) {
      const stmt = db.prepare(query);
      const isRead = /^\s*(SELECT|PRAGMA|WITH)\b/i.test(query);
      const rows = isRead ? stmt.all(...bindings) : (stmt.run(...bindings), []);
      return {
        toArray() {
          return rows;
        },
        one() {
          if (rows.length !== 1) {
            throw new Error(`Expected 1 row, got ${rows.length}`);
          }
          return rows[0];
        },
        [Symbol.iterator]() {
          return rows[Symbol.iterator]();
        },
      };
    },
  };

  const ctx = {
    storage: { sql },
  };

  const env = {
    __NOW: () => currentTimeMs,
    DIRECTORY: null,
  };

  const directoryDO = new DirectoryDO(ctx, env);

  env.DIRECTORY = {
    idFromName(name) {
      return { name };
    },
    get() {
      return directoryDO;
    },
  };

  async function req(method, path, { body, headers = {} } = {}) {
    const init = { method, headers: { ...headers } };
    if (body !== undefined) {
      init.body = typeof body === "string" ? body : JSON.stringify(body);
      if (!init.headers["content-type"]) {
        init.headers["content-type"] = "application/json";
      }
    }
    const request = new Request(`https://connect.guccibot.test${path}`, init);
    const response = await worker.fetch(request, env);
    const data = await response.json();
    return { status: response.status, data, headers: response.headers };
  }

  async function authedReq(method, path, { envId, secretHash, body, nonce = "n1", ts, sigFormat = "hex" } = {}) {
    const rawBody = body === undefined ? "" : typeof body === "string" ? body : JSON.stringify(body);
    const timestamp = ts ?? Math.floor(currentTimeMs / 1000);
    const pathname = new URL(`https://connect.guccibot.test${path}`).pathname;
    let sig = await signRequest({
      method,
      path: pathname,
      ts: String(timestamp),
      nonce,
      body: rawBody,
      secretHash,
    });
    if (sigFormat === "base64") {
      const bytes = Buffer.from(sig, "hex");
      sig = bytes.toString("base64");
    }
    return req(method, path, {
      body: body === undefined ? undefined : rawBody,
      headers: {
        "x-gucci-env": envId,
        "x-gucci-ts": String(timestamp),
        "x-gucci-nonce": nonce,
        "x-gucci-sig": sig,
      },
    });
  }

  return {
    req,
    authedReq,
    advanceSeconds(sec) {
      currentTimeMs += sec * 1000;
    },
    nowSec() {
      return Math.floor(currentTimeMs / 1000);
    },
    close() {
      db.close();
    },
  };
}

describe("GucciBot Connect Directory Worker + DO", () => {
  it("GET /health returns { ok: true }", async () => {
    const h = createTestHarness();
    try {
      const res = await h.req("GET", "/health");
      assert.equal(res.status, 200);
      assert.deepEqual(res.data, { ok: true });
    } finally {
      h.close();
    }
  });

  it("pairing happy path links both environments bidirectionally", async () => {
    const h = createTestHarness();
    try {
      const createRes = await h.req("POST", "/pair/create", {
        body: {
          environmentId: "env-mac",
          name: "Mac Studio",
          tunnelUrl: "https://mac.trycloudflare.com",
          secretHash: "hash-mac-secret",
          runners: ["claude", "codex"],
        },
      });

      assert.equal(createRes.status, 200);
      assert.match(createRes.data.code, /^[ABCDEFGHJKLMNPQRSTUVWXYZ23456789]{6}$/);
      assert.equal(createRes.data.expiresAt, h.nowSec() + 300);

      // Claim using lowercase + hyphen formatting to verify normalization.
      const formattedCode = `${createRes.data.code.slice(0, 3).toLowerCase()}-${createRes.data.code.slice(3)}`;
      const claimRes = await h.req("POST", "/pair/claim", {
        body: {
          code: formattedCode,
          environmentId: "env-linux",
          name: "Linux Box",
          tunnelUrl: "https://linux.trycloudflare.com",
          secretHash: "hash-linux-secret",
          runners: ["codex"],
        },
      });

      assert.equal(claimRes.status, 200);
      assert.deepEqual(claimRes.data.peer, {
        environmentId: "env-mac",
        name: "Mac Studio",
        tunnelUrl: "https://mac.trycloudflare.com",
        runners: ["claude", "codex"],
        online: true,
        lastSeen: h.nowSec(),
      });

      // Verify bidirectional visibility via GET /env/list for both peers.
      const macList = await h.authedReq("GET", "/env/list?environmentId=env-mac", {
        envId: "env-mac",
        secretHash: "hash-mac-secret",
      });
      assert.equal(macList.status, 200);
      assert.equal(macList.data.peers.length, 1);
      assert.equal(macList.data.peers[0].environmentId, "env-linux");
      assert.equal(macList.data.peers[0].online, true);

      const linuxList = await h.authedReq("GET", "/env/list?environmentId=env-linux", {
        envId: "env-linux",
        secretHash: "hash-linux-secret",
        sigFormat: "base64",
      });
      assert.equal(linuxList.status, 200);
      assert.equal(linuxList.data.peers.length, 1);
      assert.equal(linuxList.data.peers[0].environmentId, "env-mac");
    } finally {
      h.close();
    }
  });

  it("enforces one-time code consumption and rejects unknown codes with 404", async () => {
    const h = createTestHarness();
    try {
      const unknown = await h.req("POST", "/pair/claim", {
        body: {
          code: "ZZZZZZ",
          environmentId: "env-b",
          name: "B",
          tunnelUrl: "https://b.example",
          secretHash: "hash-b",
          runners: [],
        },
      });
      assert.equal(unknown.status, 404);

      const created = await h.req("POST", "/pair/create", {
        body: {
          environmentId: "env-a",
          name: "A",
          tunnelUrl: "https://a.example",
          secretHash: "hash-a",
          runners: ["claude"],
        },
      });

      const firstClaim = await h.req("POST", "/pair/claim", {
        body: {
          code: created.data.code,
          environmentId: "env-b",
          name: "B",
          tunnelUrl: "https://b.example",
          secretHash: "hash-b",
          runners: [],
        },
      });
      assert.equal(firstClaim.status, 200);

      const secondClaim = await h.req("POST", "/pair/claim", {
        body: {
          code: created.data.code,
          environmentId: "env-c",
          name: "C",
          tunnelUrl: "https://c.example",
          secretHash: "hash-c",
          runners: [],
        },
      });
      assert.equal(secondClaim.status, 404);
    } finally {
      h.close();
    }
  });

  it("rejects expired pairing codes with 410", async () => {
    const h = createTestHarness();
    try {
      const created = await h.req("POST", "/pair/create", {
        body: {
          environmentId: "env-a",
          name: "A",
          tunnelUrl: "https://a.example",
          secretHash: "hash-a",
          runners: [],
        },
      });
      assert.equal(created.status, 200);

      // Advance past 5-minute TTL.
      h.advanceSeconds(301);

      const expired = await h.req("POST", "/pair/claim", {
        body: {
          code: created.data.code,
          environmentId: "env-b",
          name: "B",
          tunnelUrl: "https://b.example",
          secretHash: "hash-b",
          runners: [],
        },
      });
      assert.equal(expired.status, 410);
    } finally {
      h.close();
    }
  });

  it("heartbeat updates tunnelUrl, runners, name, and online/offline staleness (>90s)", async () => {
    const h = createTestHarness();
    try {
      const created = await h.req("POST", "/pair/create", {
        body: {
          environmentId: "env-a",
          name: "Alpha",
          tunnelUrl: "https://old-a.example",
          secretHash: "hash-a",
          runners: ["claude"],
        },
      });
      await h.req("POST", "/pair/claim", {
        body: {
          code: created.data.code,
          environmentId: "env-b",
          name: "Beta",
          tunnelUrl: "https://b.example",
          secretHash: "hash-b",
          runners: ["codex"],
        },
      });

      // Advance 95s: both peers are now stale (>90s).
      h.advanceSeconds(95);

      const staleList = await h.authedReq("GET", "/env/list?environmentId=env-b", {
        envId: "env-b",
        secretHash: "hash-b",
      });
      assert.equal(staleList.status, 200);
      assert.equal(staleList.data.peers[0].online, false);

      // env-a sends heartbeat with updated URL, runners, and name.
      const hb = await h.authedReq("POST", "/env/heartbeat", {
        envId: "env-a",
        secretHash: "hash-a",
        body: {
          environmentId: "env-a",
          tunnelUrl: "https://new-a.example",
          runners: ["claude", "gemini"],
          name: "Alpha Pro",
        },
      });
      assert.equal(hb.status, 200);
      assert.equal(hb.data.ok, true);
      // From env-a's perspective, env-b hasn't heartbeated in 95s -> offline.
      assert.equal(hb.data.peers[0].environmentId, "env-b");
      assert.equal(hb.data.peers[0].online, false);

      // From env-b's perspective, env-a is now online with updated metadata.
      const freshList = await h.authedReq("GET", "/env/list?environmentId=env-b", {
        envId: "env-b",
        secretHash: "hash-b",
      });
      assert.equal(freshList.status, 200);
      assert.deepEqual(freshList.data.peers[0], {
        environmentId: "env-a",
        name: "Alpha Pro",
        tunnelUrl: "https://new-a.example",
        runners: ["claude", "gemini"],
        online: true,
        lastSeen: h.nowSec(),
      });
    } finally {
      h.close();
    }
  });

  it("unlink removes bidirectional pairing between two environments", async () => {
    const h = createTestHarness();
    try {
      const created = await h.req("POST", "/pair/create", {
        body: {
          environmentId: "env-a",
          name: "A",
          tunnelUrl: "https://a.example",
          secretHash: "hash-a",
          runners: [],
        },
      });
      await h.req("POST", "/pair/claim", {
        body: {
          code: created.data.code,
          environmentId: "env-b",
          name: "B",
          tunnelUrl: "https://b.example",
          secretHash: "hash-b",
          runners: [],
        },
      });

      const unlinkRes = await h.authedReq("POST", "/env/unlink", {
        envId: "env-a",
        secretHash: "hash-a",
        body: { peerEnvironmentId: "env-b" },
      });
      assert.equal(unlinkRes.status, 200);
      assert.deepEqual(unlinkRes.data, { ok: true, unlinked: true });

      const listA = await h.authedReq("GET", "/env/list?environmentId=env-a", {
        envId: "env-a",
        secretHash: "hash-a",
      });
      const listB = await h.authedReq("GET", "/env/list?environmentId=env-b", {
        envId: "env-b",
        secretHash: "hash-b",
      });
      assert.deepEqual(listA.data.peers, []);
      assert.deepEqual(listB.data.peers, []);
    } finally {
      h.close();
    }
  });

  it("push/register stores APNs tokens and push/notify returns { queued: N }", async () => {
    const h = createTestHarness();
    try {
      const created = await h.req("POST", "/pair/create", {
        body: {
          environmentId: "env-a",
          name: "A",
          tunnelUrl: "https://a.example",
          secretHash: "hash-a",
          runners: [],
        },
      });
      await h.req("POST", "/pair/claim", {
        body: {
          code: created.data.code,
          environmentId: "env-b",
          name: "B",
          tunnelUrl: "https://b.example",
          secretHash: "hash-b",
          runners: [],
        },
      });

      const r1 = await h.authedReq("POST", "/push/register", {
        envId: "env-a",
        secretHash: "hash-a",
        body: { deviceToken: "apns-token-1", platform: "ios" },
      });
      assert.equal(r1.status, 200);
      assert.deepEqual(r1.data, { ok: true, registered: 1 });

      const r2 = await h.authedReq("POST", "/push/register", {
        envId: "env-a",
        secretHash: "hash-a",
        body: { deviceToken: "apns-token-2", platform: "ios" },
      });
      assert.equal(r2.status, 200);
      assert.deepEqual(r2.data, { ok: true, registered: 2 });

      // Idempotent re-register of same token keeps count at 2.
      const rDup = await h.authedReq("POST", "/push/register", {
        envId: "env-a",
        secretHash: "hash-a",
        body: { deviceToken: "apns-token-1", platform: "ios" },
      });
      assert.equal(rDup.status, 200);
      assert.deepEqual(rDup.data, { ok: true, registered: 2 });

      // Paired peer env-b notifies env-a's registered devices.
      const notify = await h.authedReq("POST", "/push/notify", {
        envId: "env-b",
        secretHash: "hash-b",
        body: { targetEnvironmentId: "env-a", title: "Approval needed", body: "Run deploy?" },
      });
      assert.equal(notify.status, 200);
      assert.deepEqual(notify.data, { ok: true, queued: 2 });
    } finally {
      h.close();
    }
  });

  it("rejects unauthorized, tampered, expired-timestamp, and mismatched-env requests", async () => {
    const h = createTestHarness();
    try {
      await h.req("POST", "/pair/create", {
        body: {
          environmentId: "env-a",
          name: "A",
          tunnelUrl: "https://a.example",
          secretHash: "hash-a",
          runners: [],
        },
      });

      // Missing auth headers -> 401.
      const noAuth = await h.req("GET", "/env/list?environmentId=env-a");
      assert.equal(noAuth.status, 401);

      // Wrong secret -> 401.
      const wrongSecret = await h.authedReq("GET", "/env/list?environmentId=env-a", {
        envId: "env-a",
        secretHash: "wrong-hash",
      });
      assert.equal(wrongSecret.status, 401);

      // Stale timestamp (>300s old) -> 401.
      const staleTs = await h.authedReq("GET", "/env/list?environmentId=env-a", {
        envId: "env-a",
        secretHash: "hash-a",
        ts: h.nowSec() - 400,
      });
      assert.equal(staleTs.status, 401);

      // Authenticated as env-a but querying env-other -> 403.
      const mismatch = await h.authedReq("GET", "/env/list?environmentId=env-other", {
        envId: "env-a",
        secretHash: "hash-a",
      });
      assert.equal(mismatch.status, 403);

      // Tampered request body after signing -> 401.
      const ts = String(h.nowSec());
      const sigForOriginal = await signRequest({
        method: "POST",
        path: "/env/heartbeat",
        ts,
        nonce: "n-tamper",
        body: JSON.stringify({ tunnelUrl: "https://good.example" }),
        secretHash: "hash-a",
      });
      const tampered = await h.req("POST", "/env/heartbeat", {
        body: { tunnelUrl: "https://evil.example" },
        headers: {
          "x-gucci-env": "env-a",
          "x-gucci-ts": ts,
          "x-gucci-nonce": "n-tamper",
          "x-gucci-sig": sigForOriginal,
        },
      });
      assert.equal(tampered.status, 401);

      // Unpaired push/notify target -> 403.
      const unpairedPush = await h.authedReq("POST", "/push/notify", {
        envId: "env-a",
        secretHash: "hash-a",
        body: { targetEnvironmentId: "env-stranger", title: "Hi" },
      });
      assert.equal(unpairedPush.status, 403);
    } finally {
      h.close();
    }
  });
});
