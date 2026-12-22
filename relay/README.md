# GucciBot relay

It connects a device to its home when the two can't reach each other, for example a phone on mobile data and a Mac behind
a router. Both dial out to it and it passes their messages along. Those are encrypted from the device to the home, so
the relay sees who is connected, when, and how much they send, but not what. It stores nothing and logs nothing.

It's a Cloudflare Worker, and the free plan is enough for it.

## Deploy it

```sh
npm ci
npx wrangler deploy
```

The first time, `wrangler` opens the browser to sign in to Cloudflare. It then prints the relay's address, such as
`https://guccibot-relay.example.workers.dev`. Open it: it says "This is a GucciBot relay."

For everyone's GucciBot, put that address in `RELAY` in `rust/link/src/relay.rs`. For just your own, give it to the home
when it starts: the home tells its devices.

## Run it here

```sh
npm ci
npm test         # the real Worker code, run by Cloudflare's own runtime on this computer
npm run dev      # a relay on http://localhost:8787
```

Neither asks for an account.

## How it works

`rust/link` is the other side. All paths are WebSockets.

| Path | Who | What the relay checks |
| --- | --- | --- |
| `/v1/home/<id>` | a home | It holds the key: the relay sends 32 random bytes, and gets the home's Ed25519 public key and its signature of `guccibot-relay 1 home <this relay's host>\n` and those bytes. `<id>` is the SHA-256 of the key |
| `/v1/device/<id>` | a device | That home is connected. The home itself finds out who it is |
| `/v1/host/<room>` | a home that shows a code | The room is free |
| `/v1/join/<room>` | a device with a code | A home is in the room |

Each home and each room is a Durable Object. The host has one socket for all its guests, and each message on it starts
with the guest's number (4 bytes). `{"open": n}`, `{"closed": n}` and `{"close": n}` say who comes and goes.

A room is named after the first 3 of a code's 8 characters. The relay never learns the other 5, and can't work them out
from what it passes on. See "Joining" in [docs/homes.md](../docs/homes.md) for the odds of guessing them.

## Limits

| What | Limit |
| --- | --- |
| Connections from one address (for IPv6, one /64 network) | 60 a minute, of which 10 to join or to show a code |
| Connections to one home | 120 a minute, and 64 at a time |
| Tries in one room | 10, and it closes after 5½ minutes. The home itself allows 5 tries in 5 minutes |
| One message | 65,535 bytes, the most a Noise message can be |
| One socket | 32 MB at once and then 4 MB a second, and 4 times that for a home |

Cloudflare counts the limits per address in each of its locations, so they're approximate. The other limits are exact.

## What it costs

The sockets let their object sleep, and Cloudflare answers a home's pings without waking it, so a home without devices
uses nothing. A connected device sends and gets a small message every 6 seconds. Cloudflare counts 20 of those as one
request, so a device that's always connected uses about 1,500 of the free plan's 100,000 requests a day.
