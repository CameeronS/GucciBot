# Connecting Devices with GucciBot Environments

GucciBot lets you link multiple computers (**macOS, Windows PC, and headless Linux VMs**) and sync your bots, rules, rounds, skills, and reasoning settings across **all providers** (Claude Code, Codex, Gemini / Antigravity, and T3 Code).

## How it works

1. **GucciBot Desktop App (Mac / Windows):** Your normal GucciBot UI.
2. **`guccibot-node` (Headless daemon):** A lightweight Rust server (no GUI required) that runs on any Linux VM, Mac, or PC. It exposes an HMAC-SHA256–authenticated HTTP/SSE API on `127.0.0.1:<port>` and manages an automatic outbound **Cloudflare Tunnel (`cloudflared`)** so you never need port forwarding, static IPs, or VPN setup.
3. **`connect/` (Cloudflare Worker + Durable Object):** A tiny pairing & directory broker ($0/month on Cloudflare's free tier). It matches 6-character pairing codes (5-minute TTL, one-time use) and tracks live tunnel URLs. **No chat transcripts, files, or Vault secrets are stored in the Worker.**

---

## One-time setup: Deploy `connect/` to Cloudflare ($0/month)

Run this once on any machine with Node 22+:

```bash
cd connect
npx wrangler login
npx wrangler deploy
```

Wrangler prints your live Connect server URL, for example:

```text
https://guccibot-connect.<your-subdomain>.workers.dev
```

Verify it is live (first-time `*.workers.dev` TLS issuance can take 1–3 minutes):

```bash
curl https://guccibot-connect.<your-subdomain>.workers.dev/health
# {"ok":true}
```

---

## Connecting a Linux VM (or Instabox / VPS)

### 1. Install `cloudflared`

On Linux (`x86_64`):

```bash
mkdir -p "$HOME/.local/bin"
curl -fsSL https://github.com/cloudflare/cloudflared/releases/latest/download/cloudflared-linux-amd64 \
  -o "$HOME/.local/bin/cloudflared"
chmod +x "$HOME/.local/bin/cloudflared"
```

On macOS:

```bash
brew install cloudflared
```

On Windows:

```powershell
winget install Cloudflare.cloudflared
```

### 2. Start `guccibot-node` with an automatic Cloudflare Tunnel

```bash
cargo run --manifest-path rust/Cargo.toml -p guccibot-node -- serve \
  --port 3789 \
  --tunnel quick \
  --connect-url https://guccibot-connect.<your-subdomain>.workers.dev \
  --name "My Linux VM" \
  --data-dir "$HOME/.guccibot-node"
```

Wait ~3 seconds until it prints your live `tunnel url: https://....trycloudflare.com` and detected runners (`claude`, `codex`, `antigravity`).

> **Tip (custom domain / permanent URL):** If you use a Cloudflare Zero Trust Named Tunnel, pass `--tunnel-token <your-token>` instead of `--tunnel quick`.

### 3. Generate a 6-character pairing code

In a second shell on that machine:

```bash
cargo run --manifest-path rust/Cargo.toml -p guccibot-node -- pair \
  --data-dir "$HOME/.guccibot-node"
```

This prints a one-time 6-character code (valid for 5 minutes) and automatically advertises the node's live tunnel URL.

### 4. Pair inside GucciBot (Mac / Windows)

1. Open **GucciBot → Settings → General → Environments**.
2. Paste your Connect server URL (`https://guccibot-connect.<your-subdomain>.workers.dev`) into **Connect server** and click **Save** *(only needed once)*.
3. Click **Link machine → Pairing code**, paste the 6-character code, and click **Link machine**.

Your remote machine appears with a **green online dot**, live **latency badge**, and its detected runners.

---

## Assigning a Bot's Home Environment

Every bot has one **Home environment** so conversations and scheduled rounds never split-brain:

1. Open **Settings → Bot Profile**.
2. Choose **Home environment** (`This machine` or any linked machine such as `My Linux VM`).
3. Changes to bot names, rules, rounds, and reasoning sync automatically within ~150ms over live SSE push events.

---

## Local testing (without Cloudflare)

To test locally on one machine over loopback:

```bash
# Terminal 1: start node without a tunnel
cargo run --manifest-path rust/Cargo.toml -p guccibot-node -- serve \
  --port 3789 --tunnel none --name "Local Node" --data-dir /tmp/guccibot-test-node

# Terminal 2: read the generated secret
cat /tmp/guccibot-test-node/node.json
```

In **GucciBot → Settings → General → Environments → Link machine → Direct URL**, enter `http://127.0.0.1:3789` and the `"secret"` from `node.json`.

---

## Useful commands

- **Check node status:** `guccibot-node status --data-dir "$HOME/.guccibot-node"`
- **Unlink a machine:** Click **Unlink** in **Settings → General → Environments** (any bots homed on that machine automatically return to `This machine`).
