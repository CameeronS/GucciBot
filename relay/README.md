# GucciBot relay

It connects a device to its home when the two can't reach each other, for example a phone on mobile data and a Mac behind
a router. Both dial out to it and it passes their messages along. Those are encrypted from the device to the home, so
the relay sees who is connected, when, and how much they send, but not what. It stores and logs none of that.

It can also keep accounts, so that a new device finds the user's homes by signing in. That's optional, and off until you
[set up mail](#turn-on-signing-in). Signing in opens no home: joining still takes a code that the home shows.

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

## Turn on signing in

Signing in takes a code that comes by mail, so the Worker needs a service that sends it. It's made for
[Resend](https://resend.com), whose free plan sends 100 mails a day and 3,000 a month.

1. At Resend, add a domain of yours and set the DNS records it asks for. Wait until it says that the domain is verified.
2. Make an API key there that may only send, for that domain.
3. Here, give both to the Worker. Each command asks for the value:

   ```sh
   npx wrangler secret put MAIL_KEY     # the API key
   npx wrangler secret put MAIL_FROM    # who the mails come from, such as GucciBot <hello@example.com>
   ```

`https://<your relay>/v1/account` now says `{"signIn":true}`, and GucciBot shows "Sign in". To turn it off again, use
`npx wrangler secret delete MAIL_KEY`. The accounts stay.

Another service works when it takes the same request as Resend. Put its address in the secret `MAIL_URL`.

## Run it here

```sh
npm ci
npm test         # the real Worker code, run by Cloudflare's own runtime on this computer
npm run dev      # a relay on http://localhost:8787, where you can sign in: it writes the mails to the console
```

Neither asks for an account at Cloudflare or sends a mail. Only a Worker that's called by `localhost` or `127.0.0.1`
writes mails to the console.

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

## Accounts

`rust/link/src/account.rs` is the other side. Everything is JSON below `/v1/account`, and a problem comes back as
`{"problem": "wrongCode"}`. Most calls need the token of a signed-in device, as `Authorization: Bearer …`.

| Call | What it does |
| --- | --- |
| `GET` | `{"signIn": true}` when mail is set up |
| `POST /codes` `{email}` | Mails a code. The answer has a secret `request`, which goes with the code |
| `POST /sign-ins` `{request, code, name, platform}` | Signs a device in and answers with its `token` |
| `GET /me`, `DELETE /me` | The homes and the devices signed in. Deletes the account |
| `DELETE /devices/<id>` | Signs a device out, this one or another |
| `POST /tickets` | A `ticket` for one home |
| `POST /homes` `{ticket, id, proof, name, kind, relay}` | A home adds itself. `proof` is its public key and its signature of `guccibot-account 1 add <this host>\n<ticket>`. The answer has the home's own `token` |
| `DELETE /homes/<id>` | Takes a home off, with its own token or a device's |
| `POST /asks` `{home}` | Asks a home for a code |
| `GET /asks/<id>`, `DELETE /asks/<id>` | What came of it, and taking it back |
| `/hear`, a WebSocket | With a home's token. It gets `{"asks": […]}`, and says `{"answer": {id, is}}` and `{"card": {name, kind, relay}}` |

An account is one Durable Object, named after the SHA-256 of the address. It keeps:

- the address, the homes (id, name, kind, relay) and the signed-in devices (name, platform, when last used, to the hour);
- hashes of tokens, tickets and mailed codes. The hash of a code has the secret `request` in it, so whoever reads it can't
  try the million codes on it;
- who asked which home, for about a day at most.

Deleting an account removes all of it at once. An address that nobody signs in with is forgotten after about a day. How
often a network had codes mailed is kept for an hour, under its address.

**What stays elsewhere for a while.** Cloudflare can bring a Durable Object back to how it was in the last 30 days, and
only the owner of the Cloudflare account can do that. Resend keeps the mails it sent, with the address and the code, which
is worthless after 10 minutes. See their own pages for how long.

## Limits

| What | Limit |
| --- | --- |
| Connections from one address (for IPv6, one /64 network) | 60 a minute, and 10 more to join or to show a code |
| Connections to one home | 120 a minute, and 64 at a time |
| Tries in one room | 10, and it closes after 5½ minutes. The home itself allows 5 tries in 5 minutes |
| One message | 65,535 bytes, the most a Noise message can be |
| One socket | 32 MB at once and then 4 MB a second, and 4 times that for a home |

| Calls for accounts from one address | 120 a minute |
| Mails caused by one address | 10 an hour |
| Codes for one email address that nobody entered | 5 an hour and 10 a day. Together with the tries, guessing one is a chance of 1 in 20,000 a day |
| A mailed code | 5 tries in 10 minutes, once, only with its `request` |
| Asks to one home | 5 an hour. The home counts them too |
| One account | 50 devices (then the one unused for longest is signed out) and 20 homes |

Cloudflare counts connections and calls per address in each of its locations, so those are approximate. The other limits
are exact.

Someone who keeps asking for codes for an email address can use up its codes for the day. Nobody can sign in with that
address then, but whoever is signed in stays so, and joining with a code always works.

## What it costs

The sockets let their object sleep, and Cloudflare answers a home's pings without waking it, so a home without devices
uses nothing. A connected device sends and gets a small message every 6 seconds. Cloudflare counts 20 of those as one
request, so a device that's always connected uses about 1,500 of the free plan's 100,000 requests a day.

A home in an account has one more socket, which sleeps too. Its pings, one every 20 seconds, come to about 220 requests a
day.
